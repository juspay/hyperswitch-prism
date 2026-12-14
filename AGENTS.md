# Release compatibility

For every PR, check whether it changes an RPC or SDK contract, connector behavior, data a later flow reads, or deployment configuration. For affected changes, apply these rules.

- Test both version pairs. Existing callers must work with the candidate UCS. Existing and rollback UCS builds must still work with the callers, config, and payment state they will see. Use the actual supported versions for rollout and rollback.
- Keep Protobuf changes additive during the transition. Preserve existing field and enum numbers, types, and meanings. Keep the existing behavior for absent fields. Deploy consumer support before enabling new behavior or emitting a new status. Run Buf for schema changes and verify behavior separately.
- Exercise affected follow-up flows with state created by the other version. Preserve the interpretation of stored references, metadata, and statuses. New UCS must load the deployed config when new keys are absent. Keep config needed by rollback builds until they are retired.
- Isolate deprecated behavior behind a small compatibility adapter. Preserve existing entry points while they have callers. Record the replacement, owner, and removal criteria. Remove the adapter after consumers have migrated, affected state can still be handled, and a safe rollback target is available.
- In the PR, state which version pairs and flows you checked and what evidence you have. Identify any gap before requesting merge. For an intentional breaking schema change, follow the existing Buf approval process and reserve retired Protobuf numbers and names.
