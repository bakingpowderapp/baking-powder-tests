# Baking Powder Tests

Tests for the app in `../Baking Powder`.

- Add or change tests only when the owner asks; the owner runs everything.
- Commit and push very often: every new or changed test file the moment it compiles, before running anything. Never leave work uncommitted.
- `cargo test` runs it all. `tests/health.rs` runs `health.sh`, so a failing health check, or dead code found by `dead.sh`, fails the suite.
- This repo is public. Before committing, check the diff and message for anything sensitive: the owner's song names, personal names, emails, keys, home folder paths. If found, don't commit; flag it to the owner.
- When a segment of work is done and pushed, remove the worktrees, branches, stashes and scratch folders it made; keep anything holding unpushed work, and ask.
