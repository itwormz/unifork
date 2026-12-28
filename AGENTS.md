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

- Stack: Svelte 5 without Tailwind. Build screens from our kit in `ui/src/ui/`. If an element is missing, add it to the kit first. The kit has its own popover and combobox; take other complex behaviour (menu, date picker) from Bits UI.
- `npm run dev` in `ui/` shows every kit element in its states at `/ui/kit.html`. It is never built into the app.
- `<button>`, `<input>`, `<select>`, `<textarea>` and `<dialog>` are written only in the kit.
- Tokens: `ui/src/styles/tokens.css`. No literal colours outside it. Spacing uses a 4px grid: 2, 4, 6, 8, 12, 16, 20, 24, 32, 40, 48.
- Dialogs, menus and toasts open in the browser's top layer (`<dialog>` with `showModal()`, or `popover`), not with a higher `z-index`.
- Everything you can tap is at least 24 px. A link inside a sentence is as high as its line.
- Check new lines with the skill's `check_code.py ui/src --kit ui --changed --base origin/dev`, and each touched screen with `check_page.js` at 390 and 1440 px, in both themes, with its dialogs and menus open.
- Intended differences from the standard:
  - Base text is 13px with a line height of 1.4; the text tokens are sizes only.
  - Corners are 4px on controls and 8px on surfaces, cards included; the map board and its columns have a 14px radius.
  - The only breakpoint is 900px. `check_code.py` still reports it.
  - Toasts show at the top, under the top bar, so they never cover its buttons.
  - On a narrow screen the object panel is a `popover` over an inert page, not a `<dialog>`: crossing 900px must not remount it and lose an edit.
- Intended exceptions that `check_code.py` still reports:
  - The map's own pieces write their buttons: a card and its route button, the "+ group" tile of a column.
  - The decisions pill in the top bar and its list are a disclosure with a popover. Move them to a kit menu when a second menu needs one.
  - The spaghetti mode (an easter egg) has its own chip and colours, and the flags have their own colours.
- Anything else that does not follow these rules is a bug.
