// Layers that sit above the drawer and take Escape first: a Confirm, the open user menu, the narrow rail overlay.
// The drawer's Escape listener runs in the capture phase, before theirs; it checks this count and leaves the key to them.

export const modals = { open: 0 };
