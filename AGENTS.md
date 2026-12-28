- Run [`deslop-please`](https://github.com/deterministic-machines/deslop-please) to check for sloppy code structure.
- Errors flagged by `deslop-please` must be fixed from first principles, don't do mechanical moves to hide them.
    - `module-cycle` & `tangle`: what is the indented layer of abstraction? Which module should be at which layer?
    - `field-leak` & `shallow-module`: Why we have these fields/functions at all? What are the patterns of use? Can they be hidden behind a narrow interface? Don't fix each leak one at a time, fix them holistically.
    - `time-in-test`: what is the test waiting for? Wait for that itself, or pass the clock in and let the test set it.
    - Draw a diagram to help user understand the before and proposed after structure.
- Working notes, specs and plans go to `.local/notes/` (not tracked). Anything with real network data goes to `.local/` (not tracked).
- If `AGENTS.local.md` exists, read it: it describes the local development and test environment.

## User interface

Before changing visible UI, use the `ui-sources` skill if it is installed. Without it, follow the points below.

- Stack: Svelte 5 without Tailwind. Build screens from our kit in `ui/src/ui/`. If an element is missing, add it to the kit first; take complex behaviour (combobox, menu, popover, date picker) from Bits UI.
- `<button>`, `<input>`, `<select>`, `<textarea>` and `<dialog>` are written only in the kit.
- Tokens: `ui/src/styles/tokens.css`. No literal colours outside it. Spacing uses a 4px grid: 2, 4, 6, 8, 12, 16, 20, 24, 32, 40, 48.
- Dialogs, menus and toasts open in the browser's top layer (`<dialog>` with `showModal()`, or `popover`), not with a higher `z-index`.
- Check new lines with the skill's `check_code.py ui/src --changed --base origin/dev`, and each touched screen with `check_page.js` at 390 and 1440 px, with its dialogs and menus open.
- Intended differences from the standard: base text is 13px, the only breakpoint is 900px, map cards have a 14px radius.
- Older code does not follow all of this yet. Do not fix it in passing; that is separate work.
