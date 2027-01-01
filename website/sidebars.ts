import type {SidebarsConfig} from '@docusaurus/plugin-content-docs';
import fs from 'node:fs';
import path from 'node:path';

// Runs in Node.js at build time. Labels live here, not in the docs: each
// page's title is its file's first heading.

const referenceItems = [
  {type: 'doc', id: 'docs/reference', label: 'All reference pages'},
  {type: 'doc', id: 'docs/reference/manifest', label: 'Manifest'},
  {type: 'doc', id: 'docs/reference/indexing', label: 'Indexing'},
  {type: 'doc', id: 'docs/reference/queries', label: 'Queries'},
  {type: 'doc', id: 'docs/reference/house-rules', label: 'House rules'},
  {type: 'doc', id: 'docs/reference/agents', label: 'Agents'},
  {type: 'doc', id: 'docs/reference/citations', label: 'Check citations'},
  {type: 'doc', id: 'docs/reference/serena', label: 'Serena'},
  {type: 'doc', id: 'docs/reference/releases', label: 'Releases'},
] as const;

// The site publishes every docs/reference/*.md, so a page missing from the
// list above fails the build rather than going out with no sidebar entry.
const listed = new Set<string>(referenceItems.map((item) => item.id));
const missing = fs
  .readdirSync(path.resolve(__dirname, '../docs/reference'))
  .filter((name) => name.endsWith('.md'))
  .map((name) => `docs/reference/${name.slice(0, -'.md'.length)}`)
  .filter((id) => !listed.has(id));
if (missing.length > 0) {
  throw new Error(`docs/reference pages missing from website/sidebars.ts: ${missing.join(', ')}`);
}

const sidebars: SidebarsConfig = {
  docs: [
    {type: 'doc', id: 'README', label: 'Overview'},
    {type: 'doc', id: 'docs/why', label: 'The problem'},
    {type: 'doc', id: 'docs/how-it-works', label: 'How it works'},
    {type: 'doc', id: 'docs/comparison', label: 'How it compares'},
    {type: 'doc', id: 'docs/usage', label: 'Using codecite'},
    {
      type: 'category',
      label: 'Reference',
      collapsed: true,
      items: [...referenceItems],
    },
    {type: 'doc', id: 'docs/specs', label: 'Specs'},
    {type: 'doc', id: 'docs/roadmap', label: 'Roadmap'},
    {
      type: 'category',
      label: 'Evaluation',
      items: [
        {type: 'doc', id: 'evals/README', label: 'Overview'},
        {type: 'doc', id: 'evals/benchmarks', label: 'Benchmarks'},
        {type: 'doc', id: 'evals/agent-eval', label: 'Agent eval'},
      ],
    },
    {
      type: 'category',
      label: 'Project',
      collapsed: false,
      items: [
        {type: 'doc', id: 'docs/design', label: 'Design'},
        {
          type: 'link',
          label: 'Design specs and plans',
          href: 'https://github.com/jamescrowley321/codecite/tree/main/docs/superpowers',
        },
      ],
    },
  ],
};

export default sidebars;
