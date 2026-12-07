# Describe benchmark spot check

For James to review. These 20 of the 200 queries were drawn with
`random.Random(20261207).sample(pool, 20)`, where `pool` is all queries in
repository-directory order (`blind-peer-review`, `codecite`, `identity-model`,
`identity-stack`, `terraform-provider-descope`) and, within a repository, file
order (`d01` to `d40`). They are listed below in pool order.

The benchmark's numbers stay provisional until James has reviewed this sample.
For each query, check that the text describes one behaviour, that it reads like
something a developer new to the repository would ask, and that the labelled
files are the ones to open.

## 1. `blind-peer-review-d03`

> Where do the verdicts from all the separate critics get merged into a single go-or-halt answer for the newest snapshot?

Labels (blind-peer-review):
- `scripts/gate.cjs`

## 2. `blind-peer-review-d07`

> How do the inexpensive predictable gates get to finish first so the costly AI judges are not billed needlessly?

Labels (blind-peer-review):
- `scripts/preflight.cjs`

## 3. `blind-peer-review-d21`

> How do we police the labelled scenario data so a scenario that could never succeed is spotted?

Labels (blind-peer-review):
- `evals/validate-fixtures.mjs`

## 4. `blind-peer-review-d22`

> How do we demonstrate that each safety net actually fires on the old faulty revision and stays silent on the current one?

Labels (blind-peer-review):
- `evals/verify-guards.mjs`

## 5. `blind-peer-review-d27`

> Which character decides whether a submission satisfies stewardship obligations like admitting that an AI helped write it?

Labels (blind-peer-review):
- `lenses/policy.md`

## 6. `blind-peer-review-d37`

> Which write-up lists the bugs discovered in the frozen third-party utility together with the workarounds in force?

Labels (blind-peer-review):
- `docs/upstream-issues.md`

## 7. `blind-peer-review-d38`

> Why does a contribution raised by the stock bot login set off no automated gates, and what other login is demanded for publishing editions?

Labels (blind-peer-review):
- `docs/releases.md`

## 8. `blind-peer-review-d40`

> What explains how an adopter wires the reusable component into their codebase, toggling individual critics by commenting out lines?

Labels (blind-peer-review):
- `examples/caller-workflow.yml`

## 9. `codecite-d19`

> Which code recognises the casual ways engineers jot down a pointer to a specification, such as a paragraph symbol followed by dotted numbers or a link with a fragment?

Labels (codecite):
- `crates/codecite-core/src/citation/written.rs`

## 10. `codecite-d37`

> Where is the isolation built so a coding assistant cannot see the personal folder or the genuine repositories?

Labels (codecite):
- `evals/lib/sandbox.mjs`

## 11. `codecite-d40`

> Where is a language engine asked to rate the quality of a submitted patch against a scoring guide?

Labels (codecite):
- `evals/lib/judge.mjs`

## 12. `identity-model-d02`

> Where do we stop a burst of queries for an unrecognised key label from hammering the vendor, by limiting how often a re-download may happen?

Labels (identity-model):
- `go/pkg/jwks/cache.go`

## 13. `identity-model-d05`

> Where does a protected interface decide stamped evidence of key ownership is too old, or disagrees with the verb and address of the call it arrived with?

Labels (identity-model):
- `go/pkg/dpop/verify.go`

## 14. `identity-stack-d18`

> Which endpoint lists and filters people from our own records, as opposed to the vendor-administered participants of an organisation?

Labels (identity-stack):
- `backend/app/routers/canonical_users.py`

## 15. `identity-stack-d32`

> How does the interface decide whether the screen is phone-sized, slate-sized or workstation-sized?

Labels (identity-stack):
- `frontend/src/hooks/use-mobile.ts`

## 16. `identity-stack-d36`

> How is a hosted sign-on setup built for a lone-screen app, with a one-time proof key mandatory and refreshable sessions?

Labels (identity-stack):
- `infra/ory/modules/ory-oidc-app/main.tf`

## 17. `terraform-provider-descope-d03`

> How is the amount of detail printed from backend replies controlled by how verbose the logging is?

Labels (terraform-provider-descope):
- `internal/infra/debug.go`

## 18. `terraform-provider-descope-d05`

> When a computed attribute is still undetermined during preview, how do we reuse its earlier value only when that is safe?

Labels (terraform-provider-descope):
- `internal/models/helpers/unknown.go`

## 19. `terraform-provider-descope-d06`

> How do items like connectors, roles, templates and lists refer to one another by label in configuration while the backend uses identifiers?

Labels (terraform-provider-descope):
- `internal/models/helpers/references.go`

## 20. `terraform-provider-descope-d20`

> Where is the policy for how strong a person's secret phrase must be, its lifetime and recycling rules defined?

Labels (terraform-provider-descope):
- `internal/models/project/authentication/password.go`
