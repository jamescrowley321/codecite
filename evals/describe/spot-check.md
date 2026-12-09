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

> Where do the verdicts from all the lenses get combined into a single pass-or-block answer for the head commit?

Labels (blind-peer-review):
- `scripts/gate.cjs`

## 2. `blind-peer-review-d07`

> How do the cheap deterministic checks get to finish before the paid lenses run?

Labels (blind-peer-review):
- `scripts/preflight.cjs`

## 3. `blind-peer-review-d21`

> How do we police the labelled fixture data so a fixture that could never pass is caught?

Labels (blind-peer-review):
- `evals/validate-fixtures.mjs`

## 4. `blind-peer-review-d22`

> How do we prove that each regression guard trips on the old broken revision and stays quiet on the current one?

Labels (blind-peer-review):
- `evals/verify-guards.mjs`

## 5. `blind-peer-review-d27`

> Which lens decides whether a change complies with contribution rules such as disclosing that an AI helped write it?

Labels (blind-peer-review):
- `lenses/policy.md`
- `agents/policy.md`

## 6. `blind-peer-review-d37`

> Which write-up lists the bugs found in the pinned upstream agent action together with the workarounds in place?

Labels (blind-peer-review):
- `docs/upstream-issues.md`

## 7. `blind-peer-review-d38`

> Why does a PR opened with the default Actions token trigger no checks?

Labels (blind-peer-review):
- `docs/releases.md`

## 8. `blind-peer-review-d40`

> What shows an adopter how to wire the reusable action into their repo, toggling individual lenses by commenting lines out?

Labels (blind-peer-review):
- `examples/caller-workflow.yml`

## 9. `codecite-d19`

> Which code recognises the informal ways people write a citation for an RFC, such as a paragraph sign with dotted numbers or a URL with a fragment?

Labels (codecite):
- `crates/codecite-core/src/citation/written.rs`

## 10. `codecite-d37`

> Where is the isolation built so an agent can't see the user's own folder or the genuine repositories?

Labels (codecite):
- `evals/lib/sandbox.mjs`

## 11. `codecite-d40`

> Where is a language model asked to grade a solution's patch against a rubric?

Labels (codecite):
- `evals/lib/judge.mjs`

## 12. `identity-model-d02`

> Where do we stop a burst of lookups for an unknown key ID from hammering the provider, by limiting how often a refresh can happen?

Labels (identity-model):
- `py/src/py_identity_model/core/jwks_cache.py`
- `go/pkg/jwks/cache.go`
- `rust/src/jwks/cache.rs`

## 13. `identity-model-d05`

> Where does a resource server decide an RFC 9449 sender-constraint header is too old, or doesn't match the method and URL of the request?

Labels (identity-model):
- `go/pkg/dpop/verify.go`

## 14. `identity-stack-d18`

> Which endpoint lists and filters users from our own table, as opposed to the provider-managed tenant members?

Labels (identity-stack):
- `backend/app/routers/canonical_users.py`

## 15. `identity-stack-d32`

> How does the UI decide whether the screen is phone, tablet or desktop sized?

Labels (identity-stack):
- `frontend/src/hooks/use-mobile.ts`

## 16. `identity-stack-d36`

> How is an Ory OIDC project configured for a single-page app, with PKCE mandatory and refresh tokens allowed?

Labels (identity-stack):
- `infra/ory/modules/ory-oidc-app/main.tf`

## 17. `terraform-provider-descope-d03`

> How is the amount of detail logged from API responses controlled by the log level?

Labels (terraform-provider-descope):
- `internal/infra/debug.go`

## 18. `terraform-provider-descope-d05`

> When a computed attribute is not yet known during planning, how do we reuse its earlier saved value only when that is safe?

Labels (terraform-provider-descope):
- `internal/models/helpers/unknown.go`

## 19. `terraform-provider-descope-d06`

> How do connectors, roles, templates and lists refer to one another by name in the config while the API uses IDs?

Labels (terraform-provider-descope):
- `internal/models/helpers/references.go`

## 20. `terraform-provider-descope-d20`

> Where is the policy for how strong a user's login secret must be (minimum length, expiry and lockout after failed attempts) defined?

Labels (terraform-provider-descope):
- `internal/models/project/authentication/password.go`
