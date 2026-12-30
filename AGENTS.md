# Agent instructions for zed-bats

Build, test, lint, and release commands live in [CONTRIBUTING.md](CONTRIBUTING.md). Follow these repo-specific boundaries before making changes:

- **Grammar and highlighting live upstream.** `languages/bats/highlights.scm` is a verbatim copy of `queries/highlights.scm` from the pinned [tree-sitter-bats](https://github.com/nertzy/tree-sitter-bats) commit, and `extension.toml`'s `[grammars.bats].rev` must match the crates.io `tree-sitter-bats` version in `test/Cargo.toml` (enforced by tests). Land grammar or highlight changes in `tree-sitter-bats` and release to crates.io first, then re-pin here.
- **Check other Zed extensions, respect licenses.** Look at [Zed's language extension docs](https://zed.dev/docs/extensions/languages) and permissively licensed extensions (such as [`zed-extensions`](https://github.com/zed-extensions)) when designing `runnables.scm`, `outline.scm`, or `tasks.json`. This repo is MIT-licensed: never copy or adapt queries from Zed's GPL-licensed built-in `crates/grammars`.
- **Zed task and outline constraints.**
  - Read `ZED_*` variables with `printenv` in `languages/bats/tasks.json` so Zed's pre-shell `$ZED_` substitution does not alter commands.
  - Zed tasks have no interactive prompt; pass dynamic inputs via `runnables.scm` captures (`ZED_CUSTOM_*`) or `$ZED_SELECTED_TEXT`.
  - Outline entries only render `@name` / `@context` captures inside `@item`.
- **Naming.** Write "Bats" in prose and `bats` in identifiers, never "BATS".
- **Zed extension registry.** `zed-industries/extensions` forbids autonomous-agent PRs and AI-written PR text or review replies; leave registry PRs to a human maintainer.
