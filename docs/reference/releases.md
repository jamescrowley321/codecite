# Releases

What a release ships and how to check it before you run it.

## Verify a release binary

Each GitHub Release carries:

| File | What it is |
| --- | --- |
| `codecite-<version>-<target>.tar.gz` | The binary, one per target: `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`, `aarch64-apple-darwin` |
| `codecite-<version>-<target>.spdx.json` | Its SPDX SBOM |
| `SHA256SUMS` | The checksums |

Every target's binary is built with the `embeddings` feature (see
[Embed the chunks](indexing.md#embed-the-chunks)).

Check that an archive or SBOM was built by this repository's release
workflow from the tagged commit before you run it:

```sh
gh attestation verify codecite-0.1.0-x86_64-unknown-linux-gnu.tar.gz \
  --repo jamescrowley321/codecite \
  --signer-workflow jamescrowley321/codecite/.github/workflows/release.yml \
  --source-ref refs/tags/v0.1.0
```

`--source-ref` pins the attestation to the release tag, so a binary built
from any other ref fails the check.

## crates.io

A release also publishes the crates, so `cargo install codecite --locked`
builds the same version from crates.io. No version is published yet; until
one is, install from git as the [README](../../README.md#install) says.
