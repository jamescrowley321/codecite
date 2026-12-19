import type {SidebarsConfig} from '@docusaurus/plugin-content-docs';

// Runs in Node.js at build time. Labels live here, not in the docs: each
// page's title is its file's first heading.

const sidebars: SidebarsConfig = {
  docs: [
    {type: 'doc', id: 'README', label: 'Overview'},
    {type: 'doc', id: 'docs/usage', label: 'Using codecite'},
    {type: 'doc', id: 'docs/how-it-works', label: 'How it works'},
    {type: 'doc', id: 'docs/reference', label: 'Reference'},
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
