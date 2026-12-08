Engine: codecite

| Class | Queries | Recall@1 | Recall@10 | MRR |
| --- | ---: | ---: | ---: | ---: |
| code-behaviour | 15 | 0.00 | 0.60 | 0.19 |
| code-symbol | 15 | 0.73 | 1.00 | 0.82 |
| code-usage | 15 | 0.27 | 0.87 | 0.46 |
| spec-keyword | 18 | 0.11 | 0.67 | 0.25 |
| spec-plain | 44 | 0.00 | 0.05 | 0.01 |
| spec-requirement | 15 | 0.13 | 0.53 | 0.23 |
| **code** | 45 | 0.33 | 0.82 | 0.49 |
| **spec** | 77 | 0.05 | 0.29 | 0.11 |
| **all** | 122 | 0.16 | 0.48 | 0.25 |

Not first (rank, or - when outside the top 10):

-  -  spec-at-hash  "at_hash"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/idtoken/errors.go#L32-L34
-  -  spec-invalid-grant  "invalid_grant"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:spec/test-fixtures/authorization-code/code-exchange-error-invalid-grant.json#L2-L4
-  7  spec-cnf-jkt  "cnf jkt"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/dpop/verify.rs#L141-L149
- 10  spec-code-challenge-method  "code_challenge_method"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/token/pkce.rs#L23-L42
-  8  spec-id-token-hint  "id_token_hint"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/oidc_constants.py#L126-L140
-  -  spec-jwks-uri  "jwks_uri"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/jwks/client.rs#L381-L383
-  -  spec-token-type-hint  "token_type_hint"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/revocation/mod.rs#L527-L546
-  -  spec-token-type-access-token-urn  "urn:ietf:params:oauth:token-type:access_token"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/oidc_constants.py#L295-L303
-  -  spec-azp  "azp claim"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/identity.py#L7-L53
-  7  spec-nbf  "nbf"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/jwt/claims.rs#L709-L715
-  3  spec-authorization-pending  "authorization_pending"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/core/device_auth_logic.py#L26-L28
-  3  spec-www-authenticate-insufficient-scope  "WWW-Authenticate insufficient_scope"  top: rfc6750@sha256:c458bb43ff32#section-6.2.3
-  2  spec-iss-authorization-response  "iss parameter in authorization response"  top: rfc9207@sha256:482fca2e2591#section-3
-  7  spec-login-required  "login_required"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/oidc_constants.py#L29-L52
-  2  spec-client-assertion-type-jwt-bearer  "client_assertion_type jwt-bearer"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/oidc_constants.py#L338-L342
-  7  spec-well-known-openid-configuration  "/.well-known/openid-configuration"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/internal/integrationtest/integrationtest.go#L14
-  -  spec-plain-tv-sign-in  "how can a living-room television or set-top box with no keyboard let someone sign in"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/dpop/verify.rs#L696-L703
-  -  spec-plain-copied-credential-worthless  "how can my API make sure a copied credential is worthless to whoever grabs it"  top: rfc9396@sha256:a71380d14733#section-2.1
-  -  spec-plain-verify-identity-blob  "what must my code confirm about the signed identity blob it gets prior to believing who logged in"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/identity.py#L82-L159
-  -  spec-plain-learn-urls-from-base-address  "given just a provider's base address, how does my code learn all its URLs automatically"  top: openid-connect-core-1_0@sha256:4d016752a645#section-5.6.2.2
-  -  spec-plain-ask-if-credential-still-good  "how does an API ask the issuer if a credential it was handed is still good"  top: rfc9396@sha256:a71380d14733#section-A.2
-  -  spec-plain-kill-credentials-on-sign-out  "how do I tell the provider to kill a user's credentials when they sign out of my app"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/dpop/verify.rs#L696-L703
-  -  spec-plain-next-hop-credential  "how can an API turn the credential from its caller into a fresh one for the next hop"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/internal/integrationtest/authcode.go#L154-L211
-  -  spec-plain-rogue-program-same-handset  "how can a mobile program keep a rogue program on the same handset from grabbing what comes back after login"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:tools/release_parsers.py#L81-L83
-  -  spec-plain-throwaway-secret-length  "how long should the throwaway secret an app makes up before each sign-in be"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/core/config.py#L51-L77
-  -  spec-plain-credential-in-address-bar  "why is getting the credential straight back in the browser address bar discouraged"  top: rfc9700@sha256:c00e2234fcd7#section-4.3
-  -  spec-plain-notify-backend-signed-out  "how can the identity server notify my backend directly that someone has signed out elsewhere"  top: rfc8705@sha256:f9ca7c82d30f#section-6.2
-  -  spec-plain-app-collects-sign-in-details  "can my app collect people's sign-in details itself and pass them on"  top: rfc9396@sha256:a71380d14733#section-12
-  -  spec-plain-hidden-approval-screen  "what stops someone else's website from hiding my approval screen beneath its own content so people press approve without realising"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:.github/workflows/claude.yml#L1-L60
-  -  spec-plain-public-key-fingerprint  "how do I compute a stable fingerprint of a public key"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/dpop/key.go#L108-L109
-  -  spec-plain-credential-for-one-backend  "can I request a credential usable at just one specific backend"  top: fapi-security-profile-2_0@sha256:26a49ad19b1f#section-6.8/step-4
-  -  spec-plain-gadget-recheck-frequency  "how frequently can a living-room gadget re-check while the person finishes on their phone"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:.github/workflows/claude.yml#L121-L180
-  -  spec-plain-reply-to-missing-credential  "what should my API send back when a call arrives with no credential or a broken one"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/core/claims_validation.py#L71
-  -  spec-plain-apps-cannot-link-person  "how do I make sure two unrelated apps can't tell they're seeing the same person"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/dpop/transport.go#L100-L133
-  -  spec-plain-hand-over-login-behind-scenes  "can my code hand over everything the login needs behind the scenes beforehand, so the front-end hop carries just a handle"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/packages/fastapi-identity-model/fastapi_identity_model/rp.py#L187-L213
-  -  spec-plain-duplicate-labelled-keys  "what should happen when the provider's published key list has two entries labelled the same"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/dpop/key.rs#L795-L813
-  -  spec-plain-keep-working-after-browser-closed  "what do I ask for so my app can keep working for someone after they've closed the browser"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:tools/release_parsers.py#L105-L106
-  -  spec-plain-reply-from-wrong-provider  "my app talks to several identity providers; how do I detect that a login reply was produced by the wrong one"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/packages/fastapi-identity-model/fastapi_identity_model/rp.py#L426-L428
-  -  spec-plain-app-sign-in-fails-error  "Which error does the token endpoint return when an app's own sign-in to it fails, say with a wrong secret?"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/core/config.py#L51-L77
-  -  spec-plain-login-code-lifetime  "At most how many minutes should a one-time login code stay redeemable?"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/packages/fastapi-identity-model/fastapi_identity_model/rp.py#L187-L213
-  -  spec-plain-login-code-second-use  "May my app redeem the same one-time login code twice?"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/packages/fastapi-identity-model/fastapi_identity_model/rp.py#L187-L213
-  -  spec-plain-not-enough-permission-status  "What HTTP status should my API send when the credential is fine but doesn't carry enough permission for this call?"  top: rfc8628@sha256:4230ffd7f528#section-5.4
-  -  spec-plain-derive-what-is-sent-up-front  "If an app is able to hash, which method must it use to derive what it sends up front from its per-login secret?"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/core/config.py#L51-L77
-  -  spec-plain-cancel-unknown-credential-status  "What HTTP status does the provider return when asked to cancel a credential it doesn't recognise?"  top: rfc9101@sha256:14a98eb7f650#section-11.1
-  -  spec-plain-liveness-reply-field  "When my API asks the provider whether a credential is still live, which field of the reply is always present?"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/discovery/discovery.go#L80-L85
-  -  spec-plain-no-good-after-field  "Which registered field marks the moment after which a signed claims set is no good?"  top: rfc7519@sha256:d0ca0d6c6f8b#section-4.1
-  -  spec-plain-spot-resent-claims-set  "Which field lets a server spot that someone is sending the same signed claims set again?"  top: rfc8414@sha256:05083c732395#section-2.1
-  -  spec-plain-never-show-screen  "What do I put in the sign-in request so the provider never shows the person a screen and fails instead?"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/discovery/cache.rs#L80-L101
-  -  spec-plain-background-sign-in-needs-password  "My background sign-in can't finish because the person must type their password again. What error comes back?"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:tools/mutation_security_native.py#L503-L531
-  -  spec-plain-settings-document-path  "Given the base address of a provider, where under it do I fetch its settings document?"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/dpop/transport.go#L100-L133
-  2  spec-plain-gadget-still-waiting-error  "Which error does a living-room gadget get while the person still hasn't finished approving on their phone?"  top: rfc8628@sha256:4230ffd7f528#section-5.3
-  -  spec-plain-gadget-too-eager-error  "Which error tells a living-room gadget that it is asking for its result too often?"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/revocation/mod.rs#L1-L43
-  -  spec-plain-key-bound-scheme  "When a caller proves it holds the key its token is tied to, which word replaces Bearer at the start of the Authorization header?"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/dpop/key.go#L34-L41
-  -  spec-plain-sign-out-message-one-off-value  "When someone logs off, may the message the provider posts to my backend carry the one-off random value from their login?"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/packages/fastapi-identity-model/fastapi_identity_model/rp.py#L426-L428
-  -  spec-plain-sign-out-message-marker  "Which claim tells my backend that a server-to-server message from the provider means the person has gone?"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/jwt/claims.go#L182-L187
-  -  spec-plain-unsigned-claims-set  "Should my verifier take a claims set whose header says it carries no signature at all, when my app never opted in to that?"  top: openid-connect-core-1_0@sha256:4d016752a645#section-10.1.1
-  9  spec-plain-high-security-code-lifetime  "Under the high-security profile, for how many seconds at most may a login code be redeemable?"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/packages/fastapi-identity-model/fastapi_identity_model/rp.py#L187-L213
-  -  spec-plain-high-security-browser-parameters  "Under the high-security profile, may the app send its login parameters through the browser without first handing them over behind the scenes?"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/packages/fastapi-identity-model/fastapi_identity_model/rp.py#L426-L428
-  -  spec-plain-self-registration-bad-return-address  "Which error comes back when my app registers itself on the fly and one of its return addresses is refused?"  top: rfc6749@sha256:535362fa3b4c#section-10.13
-  -  spec-plain-self-registration-assigned-id  "When my app registers itself on the fly, which response field holds the identifier the provider assigned?"  top: openid-connect-registration-1_0@sha256:c151a4abab77#section-3.2
-  -  spec-req-dpop-proof-validation  "which steps are MUST for DPoP proof validation"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/dpop/proof.rs#L82-L143
-  -  spec-req-pkce-verifier-mismatch  "what must an authorization server do when a PKCE verifier doesn't match"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/dpop/transport.go#L100-L133
-  -  spec-req-state-required  "is the state parameter required"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/aio/http_client.py#L50-L52
-  -  spec-req-nonce-check-mandatory  "is checking the nonce mandatory when validating an ID token"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/jwt/id_token.rs#L135-L140
-  -  spec-req-discovery-issuer-match  "what must a client verify about the issuer value in fetched discovery metadata"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/discovery/cache.rs#L138-L143
-  4  spec-req-redirect-uri-exact-match  "must the authorization server compare redirect URIs by exact string match"  top: rfc6749@sha256:535362fa3b4c#section-3.1.2.3
-  -  spec-req-logout-token-validation  "which checks are required when validating a back-channel logout token"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/exceptions.py#L81-L87
-  6  spec-req-introspection-caller-auth  "must the introspection endpoint require the caller to authenticate"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/packages/fastapi-identity-model/fastapi_identity_model/middleware.py#L263-L318
-  -  spec-req-revocation-client-auth  "is client authentication required for token revocation requests"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/revocation/mod.rs#L799-L825
-  5  spec-req-aud-claim-validation  "what are the requirements for validating the aud claim in a JWT"  top: fapi-message-signing-2_0@sha256:dc59c7d55017#section-5.3.2
-  8  spec-req-post-logout-redirect-registered  "must the post_logout_redirect_uri be registered in advance"  top: openid-connect-rpinitiated-1_0@sha256:246432dafaa5#section-3
-  4  spec-req-pkce-confidential-clients  "is PKCE required for confidential clients under the security BCP"  top: fapi-security-profile-2_0@sha256:26a49ad19b1f#section-5.5
-  2  spec-req-jws-crit-header  "what must a recipient do with a crit header it does not understand"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/dpop/transport.go#L100-L133
-  7  code-rust-pkce-generator  "PKCE code verifier generator rust"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/token/pkce.rs#L18-L19
-  4  code-py-validate-id-token  "validate_id_token python"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/packages/fastapi-identity-model/fastapi_identity_model/rp.py#L243-L277
-  2  code-rust-jwks-resolve-key  "JwksClient resolve_key"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/jwks/client.rs#L45-L70
-  3  code-push-authorization-request  "push_authorization_request"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/sync/par.py#L22-L34
-  -  code-go-aud-check  "where is the aud claim checked in the go jwt package"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/jwt/options.go#L62-L66
-  2  code-excluded-paths-skip  "where are excluded paths like /health skipped by the middleware"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/packages/fastapi-identity-model/fastapi_identity_model/config.py#L9-L13
-  -  code-rust-jwks-cache  "where is the JWKS cached in the rust client"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/jwks/client.rs#L425-L426
-  4  code-dpop-htu  "how is the DPoP proof's htu built"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/dpop/verify.go#L31-L46
-  -  code-py-at-hash-check  "where is at_hash checked against the access token in python"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/idtoken/options.go#L104-L111
-  4  code-go-jwks-kid-miss  "what happens when the kid is not in the cached JWKS in go"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/sync/token_validation.py#L313-L418
-  -  code-rust-discovery-issuer-mismatch  "where does rust discovery reject an issuer mismatch"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/dpop/verify.rs#L459-L465
-  2  code-go-dpop-nonce-retry  "how does the go DPoP transport retry on use_dpop_nonce"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/dpop/transport.go#L16-L34
-  -  code-go-revocation-200  "what does go revocation return when the server answers 200 for an unknown token"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/revocation/mod.rs#L793-L798
-  -  code-rust-basic-auth-header  "how is the client_secret_basic header encoded in rust"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/introspection/options.go#L14-L16
-  3  code-go-azp-multi-aud  "where is azp checked when the id token has multiple audiences in go"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/jwt/claims.go#L182-L187
- 10  code-par-form-params  "where are the PAR form parameters assembled"  top: openid-connect-core-1_0@sha256:4d016752a645#section-6.3.3
-  5  code-logout-events-claim  "where is the back-channel logout token events claim checked"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/oidc_constants.py#L584-L587
-  7  code-rust-actor-token-type  "where does rust token exchange reject actor_token without actor_token_type"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/token/exchange.rs#L127-L139
-  2  code-client-credentials-auth-choice  "how does the client credentials request choose basic auth vs private_key_jwt"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/src/py_identity_model/core/models.py#L653-L681
-  2  code-add-middleware-state-user  "middleware add_middleware app state user claims"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/packages/fastapi-identity-model/fastapi_identity_model/rp.py#L126-L132
-  3  code-route-current-user-claims  "how to get the current user's claims in a route"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:tools/release_parsers.py#L85-L93
-  4  code-go-discovery-example  "example of fetching discovery metadata in Go"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/discovery/cache.rs#L138-L143
-  2  code-rust-client-credentials  "how to request a client credentials token in rust"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/token/mod.rs#L127-L137
-  7  code-py-introspect  "how to introspect a token python"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/introspection/introspection.go#L29-L134
-  5  code-py-create-dpop-proof  "how to create a DPoP proof for a token request python"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/dpop/proof.rs#L82-L143
-  3  code-py-pkce-pair  "generate pkce verifier and challenge python"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/token/pkce.rs#L45-L67
-  -  code-rust-token-exchange-usage  "how to do a token exchange with the rust TokenClient"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:rust/src/token/mod.rs#L139-L152
-  -  code-go-id-token-nonce  "how do I validate an id token with a nonce in go"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:go/pkg/dpop/transport.go#L100-L133
-  3  code-node-usage  "how do I use identity-model from Node / TypeScript"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:node/package.json#L2-L6
-  4  code-rp-logout-url  "how do I build the RP-initiated logout redirect URL"  top: identity-model@9458d60f4f2f20227bddf2594fd7d10cba66ea0a:py/packages/fastapi-identity-model/fastapi_identity_model/rp.py#L462-L472
