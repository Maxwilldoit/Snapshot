# Snapshot

Main workflow: capture → copy or annotate → find in History. Keep recording, clipboard history, prompts, and the desktop companion scoped to their own contexts.

- Prefer the simplest direct implementation inside existing module boundaries; check `package.json` and `Cargo.toml` before adding dependencies or custom infrastructure.
- No compatibility wrappers or one-off shims; preserve OS/IO fault tolerance (atomic writes and graceful degradation).
- Remove explanatory copy only when layout and state keep the task self-evident; preserve keyboard focus and actionable recovery on errors.
- Make each complete task a separate commit on a `codex/` branch (`main` intact) and run `npm run check` before finishing.
