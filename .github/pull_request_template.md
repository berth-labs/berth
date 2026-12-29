## Summary

<!-- What changed and why? Link related issues. -->

## Testing

- [ ] `npx tsc --noEmit`
- [ ] `npm test`
- [ ] `cargo test -p berth-core`
- [ ] `cargo check --workspace`
- [ ] Bundle/smoke test (if app/runtime behavior changed): `scripts/make-app-bundle.sh && scripts/smoke-test.sh`

## Checklist

- [ ] Source stores stay read-only and writes are backed up/rollback-safe.
- [ ] No secrets, tokens, personal paths or real session data are included.
- [ ] Tests and docs are updated for behavior, defaults or file-location changes.
