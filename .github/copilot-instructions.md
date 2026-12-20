# Copilot Instructions for NerveDeck

## UI Components
- shadcn components live in `app/src/components/ui/`. Check there before writing any custom element.
- Never use plain HTML elements (`<button>`, `<input>`, `<select>`, etc.) when a shadcn equivalent exists.
- Use the correct shadcn `variant` and `size` props rather than overriding with raw Tailwind classes on base elements.
- When building composite controls (e.g. button groups), still use shadcn `<Button>` as the building block and adjust layout/shape via `className` overrides (`rounded-none`, `border-0`, etc.).
