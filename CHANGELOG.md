# Changelog

Notable changes to `zed-bats` are documented here.

## [Unreleased]

## [0.2.0] - 2026-12-30

### Added

- Added Bats test tag support (updated to tree-sitter-bats 0.3.0): highlight `# bats file_tags=...` and `# bats test_tags=...` directives and their tag names, and run a file's tests matching a tag from the gutter (`bats --filter-tags`, task tag `bats-tag`).
- Added Bats snippets in `snippets/bats.json` (`@test`, lifecycle hooks, `run`, `load`/`bats_load_library`, `bats_require_minimum_version`, tag comments, `skip`, and separate `bats-assert`/`bats-support` helpers).
- Added `bash-language-server` support for Bats files (registered as `bats-bash-language-server`), resolving `bash-language-server` from `PATH` or installing it from npm, and defaulting `bashIde.shfmt.languageDialect` to `bats`.

## [0.1.2] - 2026-12-29

### Fixed

- Updated to the tree-sitter-bats 0.2.1 grammar, fixing an out-of-bounds read in the external scanner on non-ASCII code points inside brace expressions.

## [0.1.1] - 2026-11-03

### Changed

- Updated to the tree-sitter-bats 0.2.0 grammar. Its highlighting query only changed formatting.

## [0.1.0] - 2026-10-08

### Added

- Added a Bats language for `.bats` files and files with a `bats` shebang, using the tree-sitter-bats 0.1.0 grammar.
- Added run buttons that run a single test, by its name, or the whole file with `bats`, including functions Bats runs as tests because of a `# @test` comment.
- Added highlighting (tree-sitter-bats's own query), an outline of tests and functions, Vim text objects, brackets, indentation, comment injections, and redactions.
