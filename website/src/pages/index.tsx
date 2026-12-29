import {useState, type KeyboardEvent, type ReactNode} from 'react';
import Link from '@docusaurus/Link';
import Layout from '@theme/Layout';
import CodeBlock from '@theme/CodeBlock';

import data from '../data/examples.json';
import styles from './index.module.css';

const GITHUB = 'https://github.com/jamescrowley321/codecite';

// Every output on this page is real, written by scripts/docs-examples
// (`uv run docs_examples.py run`): regenerate the JSON to change one.
const EX = data.examples;

// A result line: what comes before the citation (a rank, or the place in a
// file that `cite check` names), the citation (or, from a CodeGraph index, a
// path and its lines), then ` · ` and what it is.
const CITE_LINE =
  /^((?:\d+\. |\S+:\d+:\d+: )?)(\S+@(?:sha256:)?[0-9a-f]{7,}\S*|\S+:\d+-\d+)( · .*)?$/;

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
  return <span className={styles.line}>{line === '' ? ' ' : line}</span>;
}

type Question = {ask: string; example: keyof typeof EX; note: ReactNode};

const QUESTIONS: Question[] = [
  {
    ask: 'Where is this defined?',
    example: 'def-vfs-read',
    note: (
      <>
        The Linux kernel mentions <code>vfs_read</code> on {data.numbers.rg_vfs_read_lines} lines.
        This is the one place that defines it.
      </>
    ),
  },
  {
    ask: 'Who calls it?',
    example: 'codegraph-callers-keycloak',
    note: 'Read straight from Keycloak’s CodeGraph index, with CodeGraph’s own confidence in each call. A SCIP index works too.',
  },
  {
    ask: 'Which of our rules apply here?',
    example: 'context-shop',
    note: 'Your team’s rules, picked by the file’s path, language and imports. This one is a small demo project.',
  },
  {
    ask: 'Do our docs still point at real code?',
    example: 'cite-check-shop',
    note: 'It exits with an error, so CI can catch the broken reference.',
  },
  {
    ask: 'Show me the exact lines',
    example: 'read-vfs-read',
    note: 'Any citation codecite prints can be read back, by you or by whoever reviews the answer.',
  },
];

// The questions as tabs over one terminal. Every panel is in the page, so the
// terminal keeps one height on wide screens.
function Demo(): ReactNode {
  const [active, setActive] = useState(0);

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    const last = QUESTIONS.length - 1;
    const next = {
      ArrowDown: active === last ? 0 : active + 1,
      ArrowUp: active === 0 ? last : active - 1,
      Home: 0,
      End: last,
    }[event.key];
    if (next === undefined) {
      return;
    }
    event.preventDefault();
    setActive(next);
    event.currentTarget.querySelectorAll<HTMLButtonElement>('[role=tab]')[next].focus();
  }

  return (
    <div className={styles.demo}>
      <div
        className={styles.tabs}
        role="tablist"
        aria-label="Questions codecite answers"
        aria-orientation="vertical"
        onKeyDown={onKeyDown}>
        {QUESTIONS.map(({ask, example}, i) => (
          <button
            key={example}
            type="button"
            role="tab"
            id={`tab-${example}`}
            aria-controls={`panel-${example}`}
            aria-selected={i === active}
            tabIndex={i === active ? 0 : -1}
            className={styles.tab}
            onClick={() => setActive(i)}>
            {ask}
          </button>
        ))}
      </div>
      <div className={styles.panels}>
        {QUESTIONS.map(({example, note}, i) => (
          <div
            key={example}
            role="tabpanel"
            id={`panel-${example}`}
            aria-labelledby={`tab-${example}`}
            tabIndex={i === active ? 0 : -1}
            className={`${styles.panel} ${i === active ? '' : styles.inactive}`}>
            <pre className={styles.output}>
              <code>
                {EX[example].split('\n').map((line, n) => (
                  <OutputLine key={n} line={line} />
                ))}
              </code>
            </pre>
            <p className={styles.note}>{note}</p>
          </div>
        ))}
      </div>
    </div>
  );
}

const STEPS: {title: string; body: ReactNode; code: string}[] = [
  {
    title: 'Install it',
    body: (
      <>
        <a href={`${GITHUB}/releases/latest`}>Download it</a> for Linux or an Apple Silicon Mac, or build it with Rust
        1.99.1 or newer and a C compiler. It also needs git.
      </>
    ),
    code: 'cargo install codecite --locked',
  },
  {
    title: 'Index and search',
    body: 'No config file and no server. The index stays on your machine.',
    code: 'cd your-repo\ncodecite index\ncodecite search "validate token"',
  },
  {
    title: 'Connect your agent',
    body: (
      <>
        In Claude Code, add the plugin. Any other MCP client can run <code>codecite mcp</code>.
      </>
    ),
    code: '/plugin marketplace add jamescrowley321/codecite\n/plugin install codecite',
  },
];

const FEATURES: {to: string; title: string; body: ReactNode}[] = [
  {
    to: '/docs/usage#search',
    title: 'Searches code and docs together',
    body: 'One ranked list across source, Markdown and any other repositories you add, each result pinned to a commit.',
  },
  {
    to: '/docs/reference/house-rules',
    title: 'Hands agents your house rules',
    body: 'Write rules in Markdown and say which files they cover. With the plugin, the agent sees the ones that apply before it edits.',
  },
  {
    to: '/docs/reference/citations#check-every-citation-in-ci',
    title: 'Keeps references honest',
    body: (
      <>
        Run <code>codecite cite check</code> in CI, and the build fails when a doc cites code that
        no longer exists.
      </>
    ),
  },
  {
    to: '/docs/specs',
    title: 'Reads specs by section',
    body: 'Look up RFC 9449 §4.3 by name, or list what a section requires. Experimental.',
  },
];

export default function Home(): ReactNode {
  return (
    <Layout
      title="Answers about your code, with the lines to prove them"
      description="codecite indexes your code, docs and team rules into one local file. You and your coding agent ask it questions, and every answer points to a file and line.">
      <main className={styles.page}>
        <header className={styles.hero}>
          <div className={styles.wrap}>
            <div className={styles.intro}>
              <h1 className={styles.title}>Answers about your code, with the lines to prove them</h1>
              <div>
                <p className={styles.lede}>
                  codecite indexes your code, docs and team rules into one local file. You and your
                  coding agent ask it questions, and every answer points to a file and line.
                </p>
                <div className={styles.actions}>
                  <a className="button button--primary button--lg" href="#try">
                    Install and try it
                  </a>
                  <Link className="button button--secondary button--lg" href={GITHUB}>
                    GitHub
                  </Link>
                </div>
              </div>
            </div>
            <Demo />
          </div>
        </header>

        <section className={styles.section} aria-labelledby="try">
          <div className={styles.wrap}>
            <h2 id="try" className={styles.h2}>
              Try it on your own repository
            </h2>
            <ol className={styles.steps}>
              {STEPS.map(({title, body, code}) => (
                <li key={title} className={styles.step}>
                  <div>
                    <h3 className={styles.h3}>{title}</h3>
                    <p>{body}</p>
                  </div>
                  <CodeBlock language="text">{code}</CodeBlock>
                </li>
              ))}
            </ol>
          </div>
        </section>

        <section className={`${styles.section} ${styles.codegraph}`} aria-labelledby="codegraph">
          <div className={`${styles.wrap} ${styles.split}`}>
            <div>
              <h2 id="codegraph" className={styles.h2}>
                Already use CodeGraph? Keep it.
              </h2>
              <p>
                codecite reads the CodeGraph index in your repository where it sits. Search its
                symbols, find callers, or query it with SQL. It never changes the index, and it
                marks any result whose file has changed since.
              </p>
              <p>
                <Link to="/docs/usage#read-a-codegraph-index">Read a CodeGraph index</Link>
              </p>
            </div>
            <CodeBlock language="text">
              {`codecite codegraph search "validate token"
codecite codegraph callers formatTokenType
codecite codegraph sql 'SELECT kind, count(*)
  FROM nodes GROUP BY kind'`}
            </CodeBlock>
          </div>
        </section>

        <section className={styles.section} aria-labelledby="features">
          <div className={styles.wrap}>
            <h2 id="features" className={styles.h2}>
              What else it does
            </h2>
            <div className={styles.features}>
              {FEATURES.map(({to, title, body}) => (
                <div key={to}>
                  <h3 className={styles.h3}>
                    <Link to={to}>{title}</Link>
                  </h3>
                  <p>{body}</p>
                </div>
              ))}
            </div>
          </div>
        </section>

        <section className={`${styles.section} ${styles.fit}`} aria-labelledby="fit">
          <div className={`${styles.wrap} ${styles.step}`}>
            <h2 id="fit" className={styles.h2}>
              When to use something else
            </h2>
            <div>
              <p>
                For an exact string you already know, use <code>rg</code>. For questions in plain
                English, Semble finds the answer more often.
              </p>
              <p>
                <Link to="/docs/comparison">See how codecite compares</Link>
              </p>
            </div>
          </div>
        </section>
      </main>
    </Layout>
  );
}
