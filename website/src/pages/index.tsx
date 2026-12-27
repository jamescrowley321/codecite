import type {ReactNode} from 'react';
import Link from '@docusaurus/Link';
import Layout from '@theme/Layout';
import CodeBlock from '@theme/CodeBlock';

import data from '../data/examples.json';
import speed from '../data/search-speed.json';
import styles from './index.module.css';

const GITHUB = 'https://github.com/jamescrowley321/codecite';

// Every example on this page is real output, written by
// scripts/docs-examples (`uv run docs_examples.py run`) from an index of the
// Linux kernel at 7d0a66e4bb90 and of ripgrep 16.0.0. Nothing here is typed
// by hand: regenerate the JSON to change an example. The search times come
// from experiments/search-speed (`uv run search-speed docs`).
const EX = data.examples;
const N = data.numbers;

const fmt = (n: number) => n.toLocaleString('en-US');
const millions = (n: number) => `${(n / 1_000_000).toFixed(1)} million`;
const minutes = Math.round(N.linux_index_seconds / 60);
// What a search costs on Linux: `codecite search`'s median over its
// questions, written by `uv run search-speed docs` in
// experiments/search-speed from its committed 30-minute run.
const LINUX_WARM_MS = Math.round(speed.linux.warm['codecite-search'].median_ms);
const COLD_MS = speed.linux.cold['codecite-search'].median_ms;
const LINUX_COLD =
  Math.round(COLD_MS) < 1000 ? `${Math.round(COLD_MS)} ms` : `${(COLD_MS / 1000).toFixed(1)} s`;

// A result line: a citation, then ` · ` and what it is. A graph result
// starts with its distance (`1 · `).
const CITE_LINE = /^((?:\d+ · )?)(\S+@[0-9a-f]{7,}\S*)( · .*)?$/;
// An rg line: path:line:text.
const RG_LINE = /^([^\s:]+:\d+:)(.*)$/;

// One line of command output, colored by what it is.
function OutputLine({line}: {line: string}): ReactNode {
  if (line.startsWith('$ ')) {
    return (
      <span className={styles.line}>
        <span className={styles.prompt} aria-hidden="true">
          ${' '}
        </span>
        <span className={styles.command}>{line.slice(2)}</span>
      </span>
    );
  }
  if (line.startsWith('…') || /· indexed \d{4}-/.test(line)) {
    return <span className={`${styles.line} ${styles.dim}`}>{line}</span>;
  }
  const cite = CITE_LINE.exec(line);
  if (cite) {
    return (
      <span className={styles.line}>
        {cite[1] && <span className={styles.dim}>{cite[1]}</span>}
        <span className={styles.cite}>{cite[2]}</span>
        {cite[3] && <span className={styles.detail}>{cite[3].replace(/^ · /, '')}</span>}
      </span>
    );
  }
  const rg = RG_LINE.exec(line);
  if (rg) {
    return (
      <span className={styles.line}>
        <span className={styles.rgPath}>{rg[1]}</span>
        {rg[2]}
      </span>
    );
  }
  return <span className={styles.line}>{line === '' ? ' ' : line}</span>;
}

// A terminal panel holding one or more examples' output, in order.
function Terminal({names, label}: {names: (keyof typeof EX)[]; label: string}): ReactNode {
  const lines = names.flatMap((name, i) => [...(i > 0 ? [''] : []), ...EX[name].replace(/\n$/, '').split('\n')]);
  return (
    <figure className={styles.terminal} aria-label={label}>
      <pre className={styles.terminalBody} tabIndex={0}>
        <code>
          {lines.map((line, i) => (
            <OutputLine key={i} line={line} />
          ))}
        </code>
      </pre>
    </figure>
  );
}

// The parts of one citation, in order, with what each one pins.
const CITATION: [part: string, label: string][] = [
  ['linux', 'source'],
  ['@7d0a66e4bb90', 'pinned commit'],
  [':fs/read_write.c', 'file'],
  ['#L552-L581', 'lines'],
];

const POINTS: {title: string; body: ReactNode}[] = [
  {
    title: 'The definition, not every mention',
    body: (
      <>
        Code is split at its definitions, and a definition whose name
        matches the query is lifted toward the top. <code>validate token</code> also finds{' '}
        <code>validateToken</code> and <code>validate_token</code>.
      </>
    ),
  },
  {
    title: 'A short list, not every match',
    body: (
      <>
        A search returns a few results by default, each with a short
        snippet, so a common name doesn&rsquo;t print thousands of lines.
        Agents use it over the CLI, an MCP server or the Claude Code plugin.
        It doesn&rsquo;t yet cut an agent&rsquo;s total tokens: in the A/B
        evals, agents with codecite used about as many or more.
      </>
    ),
  },
  {
    title: 'Local, and it scales',
    body: (
      <>
        One binary and one SQLite file per index, no server and no
        telemetry. The Linux kernel ({fmt(N.linux_files)} files,{' '}
        {millions(N.linux_chunks)} chunks) indexes in about {minutes} minutes,
        and a search there takes about {LINUX_WARM_MS} ms with the index
        in memory, and about {LINUX_COLD} from a cold cache.
      </>
    ),
  },
  {
    title: 'Measured, losses included',
    body: (
      <>
        On every change, CI runs benchmarks that give the same answer each
        time: retrieval recall on labelled queries, and file history against{' '}
        <code>git grep</code>. The job flags a regression, but it isn&rsquo;t
        a required check yet. Speed against <code>rg</code> is measured on large and small
        repositories. Where codecite loses, the results say so.
      </>
    ),
  },
];

const DOCS: {to: string; title: string; body: string}[] = [
  {
    to: '/docs',
    title: 'Overview and quick start',
    body: 'What codecite does, how to install it, and a quick start.',
  },
  {
    to: '/docs/usage',
    title: 'Using codecite',
    body: 'Index a repository, search it, read what you find and connect an agent.',
  },
  {
    to: '/docs/how-it-works',
    title: 'How it works',
    body: 'What each index is, what it answers, what it costs on Linux, and its limits.',
  },
  {
    to: '/docs/roadmap',
    title: 'Roadmap',
    body: 'Where codecite is going, in what order, and why.',
  },
  {
    to: '/docs/evals',
    title: 'Evaluation',
    body: 'The retrieval and file-history benchmarks, and the A/B eval of agents with and without codecite.',
  },
  {
    to: '/docs/design',
    title: 'Design',
    body: 'Goals, architecture and the decisions behind them.',
  },
];

export default function Home(): ReactNode {
  return (
    <Layout
      title="Search your code and docs, get exact references back"
      description="codecite indexes a repository's code and docs and answers you, or your AI coding agent, with ranked results cited to the exact file, commit and lines.">
      <main className={styles.page}>
        <header className={styles.hero}>
          <div className={styles.wrap}>
            <h1 className={styles.title}>
              Search your code and docs. Get exact references back.
            </h1>
            <p className={styles.lede}>
              Ask where something lives in a codebase and get back the few
              places that answer it, ranked. Each one is pinned to a file,
              commit and line range that you, or your AI agent, can open and
              check. Here it is on the Linux kernel.
            </p>
            <div className={styles.actions}>
              <Link className="button button--primary button--lg" to="/docs">
                Get started
              </Link>
              <Link className="button button--secondary button--lg" href={GITHUB}>
                GitHub
              </Link>
            </div>
          </div>
          <div className={`${styles.wrap} ${styles.terminalWrap}`}>
            <Terminal
              names={['search-vfs-read', 'read-vfs-read']}
              label="codecite searching the Linux kernel for vfs_read, then reading its definition"
            />
            <p className={styles.caption}>
              Searching for <code>vfs_read</code>, then reading the top hit.
            </p>
          </div>
        </header>

        <section className={styles.section} aria-labelledby="grep">
          <div className={styles.wrap}>
            <h2 id="grep" className={styles.h2}>
              The definition first, not every mention
            </h2>
            <p className={styles.prose}>
              <code>rg</code> finds {N.rg_vfs_read_lines} lines in the kernel
              that mention <code>vfs_read</code>, in path order, starting in the
              docs. codecite knows which one defines it.
            </p>
            <div className={styles.pair}>
              <Terminal names={['rg-vfs-read-head']} label="rg listing lines that mention vfs_read" />
              <Terminal names={['def-vfs-read']} label="codecite def finding the one definition of vfs_read" />
            </div>
          </div>
        </section>

        <section className={`${styles.section} ${styles.alt}`} aria-labelledby="guess">
          <div className={styles.wrap}>
            <h2 id="guess" className={styles.h2}>
              No guessing
            </h2>
            <p className={styles.prose}>
              When a name has several definitions, codecite lists them and
              marks the name ambiguous instead of picking one. A citation that
              matches more than one place is an error, never a guess, and the
              error lists the candidates.
            </p>
            <Terminal names={['def-probe']} label="codecite def listing the definitions of probe, marked ambiguous" />
          </div>
        </section>

        <section className={styles.section} aria-labelledby="citations">
          <div className={styles.wrap}>
            <h2 id="citations" className={styles.h2}>
              Every result points at exact lines
            </h2>
            <p className={styles.citation} aria-label={CITATION.map(([p]) => p).join('')}>
              {CITATION.map(([part, label]) => (
                <span key={part} className={styles.part} aria-hidden="true">
                  <span className={styles.partText}>{part}</span>
                  <span className={styles.partLabel}>{label}</span>
                </span>
              ))}
            </p>
            <p className={styles.prose}>
              A citation names the commit it was indexed at. Once the index
              moves to another commit, <code>read</code> refuses the old
              citation rather than return other lines, and a file with
              uncommitted changes is marked <code>dirty</code>. An agent builds
              on that text instead of a paraphrase, and a reviewer can check it.
            </p>
          </div>
        </section>

        <section className={`${styles.section} ${styles.alt}`} aria-labelledby="graph">
          <div className={styles.wrap}>
            <h2 id="graph" className={styles.h2}>
              Who calls it
            </h2>
            <p className={styles.prose}>
              With a SCIP index from a precise indexer, here{' '}
              <code>rust-analyzer</code> on ripgrep, <code>refs</code> and{' '}
              <code>graph</code> answer where a symbol is used and what calls
              it, each call site cited.{' '}
              <Link to="/docs/how-it-works#the-call-graph">How it works</Link>{' '}
              says where the graph comes from and where it doesn&rsquo;t reach yet.
            </p>
            <Terminal names={['graph-callers-ripgrep']} label="codecite graph callers listing the four callers of walk_builder in ripgrep" />
          </div>
        </section>

        <section className={styles.section} aria-labelledby="why">
          <div className={styles.wrap}>
            <h2 id="why" className={styles.h2}>
              Why use it
            </h2>
            <div className={styles.points}>
              {POINTS.map(({title, body}) => (
                <div key={title} className={styles.point}>
                  <h3 className={styles.h3}>{title}</h3>
                  <p>{body}</p>
                </div>
              ))}
            </div>
          </div>
        </section>

        <section className={`${styles.section} ${styles.alt}`} aria-labelledby="install">
          <div className={`${styles.wrap} ${styles.install}`}>
            <div>
              <h2 id="install" className={styles.h2}>
                Install
              </h2>
              <p className={styles.prose}>
                Build the binary from the repository. No release has been cut
                yet. It needs Rust 1.99.1 or newer, a C compiler and <code>git</code>.
              </p>
            </div>
            <div className={styles.installSteps}>
              <CodeBlock language="sh">
                cargo install --git https://github.com/jamescrowley321/codecite codecite --locked
              </CodeBlock>
              <p className={styles.prose}>Then register the MCP server with your agent, for example Claude Code:</p>
              <CodeBlock language="sh">claude mcp add codecite -- codecite mcp</CodeBlock>
              <p className={styles.prose}>
                The <Link to="/docs">quick start</Link> walks through indexing
                and searching the repository you are in.
              </p>
            </div>
          </div>
        </section>

        <section className={styles.section} aria-labelledby="docs">
          <div className={styles.wrap}>
            <h2 id="docs" className={styles.h2}>
              Look something up
            </h2>
            <ul className={styles.docs}>
              {DOCS.map(({to, title, body}) => (
                <li key={to}>
                  <Link to={to} className={styles.doc}>
                    <span className={styles.docTitle}>{title}</span>
                    <span className={styles.docBody}>{body}</span>
                  </Link>
                </li>
              ))}
            </ul>
          </div>
        </section>
      </main>
    </Layout>
  );
}
