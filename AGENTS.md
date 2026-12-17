# Release compatibility

For every PR, check whether it changes an RPC or SDK contract, connector behavior, stored payment state consumed by a later operation, or deployment configuration.

- **Rollout and rollback.** Verify deployed callers work with the candidate UCS. Verify each supported rollback build works with the callers, config, and payment state it would encounter after rollback, including state written by the candidate. Use the versions in the deployment plan.
- **Protobuf.** Keep schema changes additive while versions coexist. Preserve existing field and enum numbers, field types, meanings, and behavior when a field is absent. Run Buf for schema changes and test behavior separately. If an older receiver cannot handle a new value or behavior, keep it disabled until all receivers that can encounter it support it and the rollback plan accounts for it.
- **Payment flows.** When stored state changes, test that the candidate can continue a payment started by deployed UCS and that rollback UCS can continue a payment started by the candidate. For example, authorize on one version and capture on the other.
- **Configuration.** New UCS must start and preserve existing behavior when new keys are absent. If a config format changes, accept both formats during rollout. Keep config compatible with supported rollback builds until they are retired.
- **Deprecation.** Isolate deprecated behavior behind a small compatibility adapter. Keep existing entry points while callers use them. Record the replacement, owner, and removal criteria.
- **PR evidence.** State which versions and flows you checked, what passed, and any remaining gaps before requesting merge.

Use `proto-breaking-approved` only after a maintainer reviews the evidence in the PR and confirms one of these cases:

- All affected consumers have migrated in every affected environment and no longer use the old contract.
- No supported consumer depends on the contract. For example, release history shows the field never shipped in a supported release. A quiet traffic window alone is insufficient evidence.

In either case, verify that supported rollback builds and existing payments can still work after the change. When removing fields or enum values, reserve their numbers and names.
