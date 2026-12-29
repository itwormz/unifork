<script lang="ts">
  // Every kit element in its states, with synthetic data, to compare against the standard and to check by eye.
  import { toast } from "../lib/shell/toast.svelte";
  import { setTheme } from "../lib/prefs/prefs";
  import { view, type Theme } from "../lib/prefs/state.svelte";
  import Button from "../ui/Button.svelte";
  import Checkbox from "../ui/Checkbox.svelte";
  import Combobox from "../ui/Combobox.svelte";
  import Dialog from "../ui/Dialog.svelte";
  import Field from "../ui/Field.svelte";
  import Flag from "../ui/Flag.svelte";
  import Icon, { type Name } from "../ui/Icon.svelte";
  import IconButton from "../ui/IconButton.svelte";
  import Input from "../ui/Input.svelte";
  import KeyValue from "../ui/KeyValue.svelte";
  import LinkButton from "../ui/LinkButton.svelte";
  import OrderedList from "../ui/OrderedList.svelte";
  import Popover from "../ui/Popover.svelte";
  import Section from "../ui/Section.svelte";
  import Segmented from "../ui/Segmented.svelte";
  import Select from "../ui/Select.svelte";
  import Skeleton from "../ui/Skeleton.svelte";
  import StatusPill from "../ui/StatusPill.svelte";
  import Switch from "../ui/Switch.svelte";
  import Tabs from "../ui/Tabs.svelte";
  import Textarea from "../ui/Textarea.svelte";
  import Toasts from "../ui/Toasts.svelte";

  const icons: Name[] = ["map", "journal", "settings", "logout", "sun", "moon", "monitor", "close", "chevron", "info", "grip", "menu", "check", "up", "down", "warning", "reset"];
  const themes = [
    { value: "system", label: "System" },
    { value: "light", label: "Light" },
    { value: "dark", label: "Dark" },
  ];

  let name = $state("Office");
  let count = $state("7");
  let time = $state("03:00");
  let notes = $state("192.0.2.10\n192.0.2.11");
  let kind = $state("domains");
  let device = $state("");
  let size = $state("md");
  let tab = $state("overview");
  let checked = $state(true);
  let on = $state(true);
  let pressed = $state("normal");
  let exits = $state([
    { key: "nl", label: "WireGuard NL", status: "ok" as const },
    { key: "de", label: "OpenVPN DE", status: "down" as const },
    { key: "office", label: "Office", status: "off" as const },
  ]);
  let dialogOpen = $state(false);
  let menuOpen = $state(false);
  let menuAnchor = $state<HTMLElement>();

  const devices = [
    { value: "aa", label: "Pixel 8", detail: "198.51.100.5" },
    { value: "bb", label: "ThinkPad", detail: "198.51.100.30" },
    { value: "cc", label: "Camera", detail: "198.51.100.44" },
  ];
</script>

<main>
  <header>
    <h1>Kit</h1>
    <Segmented value={view.theme} options={themes} label="Theme" onchange={(value) => setTheme(value as Theme)} />
  </header>

  <div class="grid">
    <Section title="Button">
      <div class="row">
        <Button variant="primary">Save</Button>
        <Button>Cancel</Button>
        <Button variant="text">Details</Button>
        <Button variant="danger">Delete</Button>
      </div>
      <div class="row">
        <Button disabled>Disabled</Button>
        <Button busy>Busy</Button>
        {#each ["gentle", "normal", "frequent"] as p (p)}
          <Button pressed={pressed === p} onclick={() => (pressed = p)}>{p}</Button>
        {/each}
      </div>
    </Section>

    <Section title="IconButton and LinkButton">
      <div class="row">
        <IconButton icon="menu" label="Menu" />
        <IconButton icon="close" label="Close" />
        <IconButton icon="close" label="Remove" iconSize={16} />
        <IconButton icon="close" label="Disabled" disabled />
      </div>
      <div class="row">
        <IconButton icon="reset" label="Reset" size="sm" />
        <IconButton icon="close" label="Close the hint" size="sm" tone="inherit" />
      </div>
      <p>Text with a <LinkButton inline onclick={() => toast("Opened")}>link inside it</LinkButton> that opens something.</p>
      <div class="narrow"><LinkButton truncate title="A very long group name that does not fit">A very long group name that does not fit</LinkButton></div>
      <LinkButton tone="inherit" wide expanded={false}>▸ A row that opens</LinkButton>
    </Section>

    <Section title="Fields">
      <Field label="Name" hint="Shown on the map.">
        {#snippet children(id)}<Input {id} bind:value={name} />{/snippet}
      </Field>
      <Field label="Keep the last" error="Between 1 and 365.">
        {#snippet children(id)}<Input {id} type="number" min={1} max={365} invalid bind:value={count} />{/snippet}
      </Field>
      <div class="row">
        <Input type="time" label="Time (UTC)" bind:value={time} />
        <span class="fill"><Input type="search" label="Find" placeholder="Find a device" value="" /></span>
      </div>
      <Field label="Addresses">
        {#snippet children(id)}<Textarea {id} rows={3} bind:value={notes} />{/snippet}
      </Field>
      <Field label="Type">
        {#snippet children(id)}<Select {id} bind:value={kind} options={[{ value: "domains", label: "Domains → IP (auto)" }, { value: "list", label: "List by URL" }, { value: "ip", label: "IP addresses" }]} />{/snippet}
      </Field>
      <Field label="Device">
        {#snippet children(id)}<Combobox {id} bind:value={device} options={devices} placeholder="Pick a device" filter={(o, q) => o.label.toLowerCase().includes(q.toLowerCase())} empty={(q) => `Nothing matches “${q}”`} />{/snippet}
      </Field>
      <Field label="Disabled">
        {#snippet children(id)}<Input {id} value="203.0.113.7" disabled />{/snippet}
      </Field>
    </Section>

    <Section title="Choice">
      <Checkbox bind:checked label="Enabled" />
      <Checkbox checked={false} label="Kill Switch" hint="Blocks traffic when the exit is down." />
      <Checkbox checked={false} label="Disabled" disabled />
      <div class="row">
        <Checkbox checked hideLabel label="LAN · 192.0.2.0/24" />
        <Checkbox checked={false}><span>Pixel 8</span> <span class="muted">198.51.100.5</span></Checkbox>
      </div>
      <Switch bind:checked={on} label="Check for updates" />
      <Switch checked={false} label="Install updates automatically" disabled />
      <Segmented value={size} options={[{ value: "sm", label: "Small" }, { value: "md", label: "Medium" }, { value: "lg", label: "Large" }]} label="Size" onchange={(v) => (size = v)} />
      <Tabs tabs={[{ id: "overview", label: "Overview" }, { id: "settings", label: "Settings" }, { id: "journal", label: "Journal" }]} active={tab} label="Tabs" onchange={(id) => (tab = id)} idBase="kit" />
      <OrderedList items={exits} label="Exits" onmove={(from, to) => { const next = [...exits]; next.splice(to, 0, ...next.splice(from, 1)); exits = next; }} onremove={(key) => (exits = exits.filter((e) => e.key !== key))} />
    </Section>

    <Section title="Show">
      <KeyValue label="Type" value="Domains → IP (auto)" />
      <KeyValue label="Source" items={["video.example.com", "cdn.example.net", "img.example.org", "example.com", "example.net", "example.org"]} />
      <KeyValue label="State" value="applied" highlight />
      <div class="row">
        <StatusPill online age={12} />
        <StatusPill online={false} age={null} />
        <Flag code="en" />
        <Flag code="ru" />
      </div>
      <Skeleton rows={2} height={32} label="Loading" />
      <div class="row icons">
        {#each icons as icon (icon)}<span title={icon}><Icon name={icon} /></span>{/each}
      </div>
    </Section>

    <Section title="Layers">
      <div class="row">
        <Button onclick={() => (dialogOpen = true)}>Open a dialog</Button>
        <span bind:this={menuAnchor}><Button onclick={() => (menuOpen = !menuOpen)}>Open a popover</Button></span>
        <Button onclick={() => toast("Saved")}>Show a toast</Button>
      </div>
    </Section>
  </div>
</main>

{#if dialogOpen}
  <Dialog label="A dialog" oncancel={() => (dialogOpen = false)}>
    <div class="dialog">
      <h2>Delete the rule?</h2>
      <p>The router keeps working with the other rules.</p>
      <div class="row end">
        <Button onclick={() => (dialogOpen = false)}>Cancel</Button>
        <Button variant="danger" onclick={() => { dialogOpen = false; toast("Deleted"); }}>Delete</Button>
      </div>
    </div>
  </Dialog>
{/if}
<svelte:window
  onkeydown={(e) => {
    // Escape closes the popover and the focus goes back to its button, as in the app's own lists. A dialog opened
    // over it takes Escape first.
    if (e.key !== "Escape" || !menuOpen || dialogOpen) return;
    e.preventDefault();
    menuOpen = false;
    menuAnchor?.querySelector("button")?.focus();
  }}
/>
{#if menuOpen && menuAnchor}
  <Popover anchor={menuAnchor} align="end">
    <div class="menu">
      {#each devices as d (d.value)}<LinkButton tone="inherit" wide onclick={() => (menuOpen = false)}>{d.label}</LinkButton>{/each}
    </div>
  </Popover>
{/if}
<Toasts />

<style>
  main {
    display: flex;
    flex-direction: column;
    gap: 24px;
    width: min(100%, 1280px);
    margin: 0 auto;
    padding: 24px;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
  }
  h1 {
    margin: 0;
    font-size: var(--text-size-xl);
  }
  h2 {
    margin: 0;
    font-size: var(--text-size-lg);
  }
  p {
    margin: 0;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 360px), 1fr));
    gap: 16px;
    align-items: start;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .end {
    justify-content: flex-end;
  }
  .fill {
    flex: 1;
    min-width: 0;
  }
  .narrow {
    width: 160px;
  }
  .muted {
    color: var(--muted);
  }
  .icons {
    color: var(--muted);
  }
  .dialog {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 20px;
  }
  .menu {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 8px 12px;
  }
</style>
