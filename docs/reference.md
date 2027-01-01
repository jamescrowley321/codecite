# codecite reference

The full detail behind the [usage guide](usage.md), one page per task. Spec
handling is on [its own page](specs.md).

| Page | What it covers |
| --- | --- |
| [Manifest](reference/manifest.md) | Every manifest field, file roles, documents and adapters, the opt-in license policy, and `codecite add`. |
| [Indexing](reference/indexing.md) | What `codecite index` does and skips, embeddings, `.codecite.toml` for a work tree, git hooks, `codecite corpora` and staleness. |
| [Queries](reference/queries.md) | `search`, `grep`, `read`, `def`, `refs`, `graph` and `codegraph`: their options, output, JSON and limits. |
| [House rules](reference/house-rules.md) | Writing guidance documents, `codecite context`, and hooks that push the rules on every edit. |
| [Agents](reference/agents.md) | The MCP server's tools and limits, `codecite assist` and its hook recipes, and the Claude Code plugin. |
| [Check citations](reference/citations.md) | `codecite cite` for one citation and `codecite cite check` for every citation in CI. |
| [Serena](reference/serena.md) | Running Serena beside codecite for exact definitions, references and implementations, and which tool to use when. |
| [Releases](reference/releases.md) | Verifying a release binary and installing from crates.io. |

## Where each section lives

Each heading below is a section this page used to hold; it points at the
page that holds it now, so older links still land.

## Corpora and indexing

Now split between [Manifest](reference/manifest.md) and
[Indexing](reference/indexing.md).

### Write a manifest

See [Manifest: Write a manifest](reference/manifest.md#write-a-manifest).

#### Set a source's roles

See [Manifest: Set a source's roles](reference/manifest.md#set-a-sources-roles).

#### Opt in to the license policy

See [Manifest: Opt in to the license policy](reference/manifest.md#opt-in-to-the-license-policy).

### Add repositories

See [Manifest: Add repositories](reference/manifest.md#add-repositories).

### Index

See [Indexing: Index](reference/indexing.md#index).

### Embed the chunks

See [Indexing: Embed the chunks](reference/indexing.md#embed-the-chunks).

### Index a work tree without a manifest

See [Indexing: Index a work tree without a manifest](reference/indexing.md#index-a-work-tree-without-a-manifest).

### Keep it current from git hooks

See [Indexing: Keep it current from git hooks](reference/indexing.md#keep-it-current-from-git-hooks).

### List corpora

See [Indexing: List corpora](reference/indexing.md#list-corpora).

## Commands

Now on [Queries](reference/queries.md), except stale checkouts, which are on
[Indexing](reference/indexing.md).

### A stale local checkout

See [Indexing: A stale local checkout](reference/indexing.md#a-stale-local-checkout).

### Leave the corpus out

See [Queries: Leave the corpus out](reference/queries.md#leave-the-corpus-out).

### Search

See [Queries: Search](reference/queries.md#search).

#### With embeddings

See [Queries: With embeddings](reference/queries.md#with-embeddings).

### Grep

See [Queries: Grep](reference/queries.md#grep).

### Read

See [Queries: Read](reference/queries.md#read).

### Find a definition

See [Queries: Find a definition](reference/queries.md#find-a-definition).

### Find references and callers

See [Queries: Find references and callers](reference/queries.md#find-references-and-callers).

### Read a CodeGraph index

See [Queries: Read a CodeGraph index](reference/queries.md#read-a-codegraph-index).

## House rules

Now on [House rules](reference/house-rules.md).

### Write guidance

See [House rules: Write guidance](reference/house-rules.md#write-guidance).

### Get the rules for a file

See [House rules: Get the rules for a file](reference/house-rules.md#get-the-rules-for-a-file).

#### Push the rules on every edit

See [House rules: Push the rules on every edit](reference/house-rules.md#push-the-rules-on-every-edit).

## Agents

Now on [Agents](reference/agents.md).

### Connect an agent

See [Agents: Connect an agent](reference/agents.md#connect-an-agent).

### Add codecite to the agent's own searches

See [Agents: Add codecite to the agent's own searches](reference/agents.md#add-codecite-to-the-agents-own-searches).

### Install the Claude Code plugin

See [Agents: Install the Claude Code plugin](reference/agents.md#install-the-claude-code-plugin).

## Check citations

Now on [Check citations](reference/citations.md).

### Check a citation

See [Check citations: Check a citation](reference/citations.md#check-a-citation).

### Check every citation in CI

See [Check citations: Check every citation in CI](reference/citations.md#check-every-citation-in-ci).

## Releases

Now on [Releases](reference/releases.md).

### Verify a release binary

See [Releases: Verify a release binary](reference/releases.md#verify-a-release-binary).
