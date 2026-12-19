import type {SidebarsConfig} from '@docusaurus/plugin-content-docs';

// Runs in Node.js at build time. Labels live here, not in the docs: each
// page's title is its file's first heading.

const sidebars: SidebarsConfig = {
  docs: [
    {type: 'doc', id: 'README', label: 'Overview'},
    {type: 'doc', id: 'docs/usage', label: 'Using codecite'},
    {type: 'doc', id: 'docs/how-it-works', label: 'How it works'},
    {
      type: 'category',
      label: 'Reference',
      collapsed: true,
      items: [
        {type: 'doc', id: 'docs/reference', label: 'All reference pages'},
        {type: 'doc', id: 'docs/reference/manifest', label: 'Manifest'},
        {type: 'doc', id: 'docs/reference/indexing', label: 'Indexing'},
        {type: 'doc', id: 'docs/reference/queries', label: 'Queries'},
        {type: 'doc', id: 'docs/reference/house-rules', label: 'House rules'},
        {type: 'doc', id: 'docs/reference/agents', label: 'Agents'},
        {type: 'doc', id: 'docs/reference/citations', label: 'Check citations'},
        {type: 'doc', id: 'docs/reference/releases', label: 'Releases'},
      ],
    },
    {type: 'doc', id: 'docs/specs', label: 'Specs'},
    {type: 'doc', id: 'docs/roadmap', label: 'Roadmap'},
    {type: 'doc', id: 'evals/README', label: 'Evaluation'},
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
