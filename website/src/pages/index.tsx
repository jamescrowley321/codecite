import type {ReactNode} from 'react';
import Link from '@docusaurus/Link';
import Layout from '@theme/Layout';
import CodeBlock from '@theme/CodeBlock';

import styles from './index.module.css';

const GITHUB = 'https://github.com/jamescrowley321/codecite';

// The search at the top of the README, verbatim: the command, its
// summary line and its three hits. Each hit is split to color it, and its
// kind and first line go on a second, indented line so nothing runs off the
// panel; the CLI prints them on one line.
const QUERY = 'codecite search codecite "detect license file" --limit 3';
const SUMMARY = '3 results · adapt · indexed 2026-12-03T03:25:20Z';
const HITS: [cite: string, kind: string, first: string][] = [
  [
    'codecite@18975fee4cce:crates/codecite-index/src/license.rs#L126-L159',
    'function detect_license',
    "/// Matches the license files at `dir`'s top level. Only regular files",
  ],
  [
    'codecite@18975fee4cce:crates/codecite-index/src/license.rs#L274-L282',
    'function detect',
    'fn detect(files: &[(&str, &str)]) -> DetectedLicense {',
  ],
  [
    'codecite@18975fee4cce:crates/codecite-index/src/manifest.rs#L219-L227',
    'function license',
    '/// The license as the manifest writes it, when it gives one.',
  ],
];

// The parts of one citation, in order, with what each one pins.
const CITATION: [part: string, label: string][] = [
  ['codecite', 'repository'],
  ['@18975fee4cce', 'pinned commit'],
  [':crates/codecite-index/src/license.rs', 'file'],
  ['#L126-L159', 'lines'],
];

const POINTS: {title: string; body: ReactNode}[] = [
  {
    title: 'Find it without knowing its name',
    body: (
      <>
        Code and docs are ranked together, and names match however they are
        written: <code>validate token</code> finds <code>validateToken</code>,{' '}
        <code>validate_token</code> and <code>validate-token</code>.
      </>
    ),
  },
  {
    title: 'Less context for agents',
    body: (
      <>
        An agent gets a short ranked list, not a wall of grep output, then
        reads only the lines it needs. It works over the CLI, an MCP server
        or the Claude Code plugin.
      </>
    ),
  },
  {
    title: 'Local and fast',
    body: (
      <>
        One binary and one SQLite file per index. There is no server and no
        telemetry, and re-indexing only rewrites what changed.
      </>
    ),
  },
  {
    title: 'Tested against agents without it',
    body: (
      <>
        An A/B eval gives the same agent the same task with and without
        codecite. A change that makes agents fail more often or run much
        slower doesn&rsquo;t ship.
      </>
    ),
  },
];

const DOCS: {to: string; title: string; body: string}[] = [
  {
    to: '/docs',
    title: 'Overview and quick start',
    body: 'What codecite does, how to install it, and a four-step quick start.',
  },
  {
    to: '/docs/usage',
    title: 'Using codecite',
    body: 'Every command, by the job you want done, plus manifests and agent setup.',
  },
  {
    to: '/docs/evals',
    title: 'Evaluation',
    body: 'How codecite is tested against agents working without it.',
  },
  {
    to: '/docs/design',
    title: 'Design',
    body: 'Goals, architecture and the decisions behind them.',
  },
];

function Terminal(): ReactNode {
  return (
    <figure className={styles.terminal} aria-label="An example codecite search">
      <pre className={styles.terminalBody} tabIndex={0}>
        <code>
          <span className={styles.line}>
            <span className={styles.prompt} aria-hidden="true">
              ${' '}
            </span>
            {QUERY}
          </span>
          <span className={`${styles.line} ${styles.dim}`}>{SUMMARY}</span>
          {HITS.map(([cite, kind, first]) => (
            <span key={cite} className={styles.line}>
              <span className={styles.cite}>{cite}</span>
              <span className={styles.detail}>
                <span className={styles.kind}>{kind}</span>
                <span className={styles.dim}> · </span>
                {first}
              </span>
            </span>
          ))}
        </code>
      </pre>
    </figure>
  );
}

export default function Home(): ReactNode {
  return (
    <Layout
      title="Search your code and docs, get exact references back"
      description="codecite searches a repository's code and docs from the terminal and answers with exact file-and-line references that you, or your AI coding agent, can open and check.">
      <main className={styles.page}>
        <header className={styles.hero}>
          <div className={styles.wrap}>
            <h1 className={styles.title}>
              Search your code and docs. Get exact references back.
            </h1>
            <p className={styles.lede}>
              Ask codecite in plain words and get the matching functions,
              classes and doc sections, best first. Every hit says exactly
              which file and lines it came from, so you, or your AI coding
              agent, can open it and check. It works from a terminal or over
              MCP, and it all stays local.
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
            <Terminal />
          </div>
        </header>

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
              <code>codecite read</code> turns a citation back into the lines
              it names, exactly as they were at that commit, so an agent
              builds on real code instead of a paraphrase. A citation that
              doesn&rsquo;t resolve to exactly one span is an error listing
              the candidates, never a guess.
            </p>
          </div>
        </section>

        <section className={`${styles.section} ${styles.alt}`} aria-labelledby="why">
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

        <section className={styles.section} aria-labelledby="install">
          <div className={`${styles.wrap} ${styles.install}`}>
            <div>
              <h2 id="install" className={styles.h2}>
                Install
              </h2>
              <p className={styles.prose}>
                Build the binary from the repository. No release has been cut
                yet. It needs Rust 1.99.1 or newer and a C compiler.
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

        <section className={`${styles.section} ${styles.alt}`} aria-labelledby="docs">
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
