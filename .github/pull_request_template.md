## What does this change?

<!-- One or two sentences. Link the issue if there is one: Closes #123 -->

## How does it sound?

<!-- For DSP changes: attach a short before/after clip or describe what changed audibly. -->

## Checklist

- [ ] `pnpm lint:rust` and `pnpm test:rust` pass locally
- [ ] `pnpm check` passes (if web code changed)
- [ ] No allocation, locks or I/O added to any `process()` path
- [ ] New pedal? Added to `REGISTRY`, original name, no manufacturer trademarks
- [ ] Commit messages follow Conventional Commits, e.g. `feat(proto-fuzz): add gate`
