# Contributing to Noise Pedal Lab

Thanks for helping! This project is young, so the process is light.

## Workflow

1. Open or pick an issue. For anything large, discuss the approach first.
2. Branch from `main` (short-lived branches; no long-running `develop`).
3. Keep CI green locally: `pnpm lint:rust`, `pnpm test:rust`, `pnpm check`.
4. Open a pull request. One maintainer review is required; PRs are squash-merged.

Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/)
with a scope, e.g. `feat(proto-fuzz): add input gate` or `fix(engine): bypass click`.

## Adding a pedal

1. Create `crates/npl-pedals/src/<your_pedal>.rs` implementing the `Pedal` trait,
   with a static `PedalDescriptor` (stable `id`s for the pedal and every parameter).
2. Register it at the **end** of `REGISTRY` in `crates/npl-pedals/src/lib.rs`.
3. Run `cargo test -p npl-pedals`: the shared safety tests (finite output,
   bounded output, NaN-safe parameters, silence after reset, odd block sizes)
   run against every registered pedal automatically.
4. Include a short before/after audio clip in the PR description.

The UI is generated from descriptors, so no web changes are needed.

## Real-time rules

Code reachable from `process()` or `set_param()` must not allocate, lock,
block, log or do I/O. Allocate in `prepare()`. Smooth every parameter.

## Naming and trademarks

Model circuits, not brands. Use original pedal names; you may write
"inspired by the circuit topology of ..." in docs, but no manufacturer
logos, product photos or look-alike artwork.

## Licensing of contributions

The project is licensed GPL-3.0-or-later. By contributing you agree your
contribution is licensed under the same terms. (The project may introduce a
contributor agreement before accepting outside contributions; this will be
announced here first.)
