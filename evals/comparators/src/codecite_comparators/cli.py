"""`codecite-comparator`: run one other code-search tool over the history or describe
benchmark, by hand, and write its report in `codecite-bench --json`'s shape, so the
benchmark's scorecard shows it beside codecite as a committed comparator.

    uv run codecite-comparator --bench history --tool semble
    uv run codecite-comparator --bench describe --tool zoekt --repo codecite

Everything about the tool comes from experiments/side-by-side (#441): its adapter (the
command, its output parser and its index steps), the question loader with the committed
grep keywords (`keywords.json`), the private work tree at the pin and the call itself. This
module only turns its calls into a report. Reports never gate: the bench gate reads
codecite, grep and popular alone.

History reports go to `evals/history/results/<repo>-<tool>.json`, describe reports to
`evals/describe/comparators/<repo>-<tool>.json`. Each records the tool's version, the day
it ran, the pin and the sha256 of the queries file, so a scorecard can say when it is stale.
Each repository's clone must be at `~/.cache/codecite/history/<repo>`, where
`evals/history/run.sh` keeps it.
"""

import argparse
import hashlib
import json
import sys
import tempfile
from datetime import date
from pathlib import Path

from side_by_side import questions, tools
from side_by_side import run as sbs

EVALS = questions.REPO_ROOT / 'evals'
BENCHES = {
    'history': (questions.HISTORY, EVALS / 'history' / 'results'),
    'describe': (questions.DESCRIBE, EVALS / 'describe' / 'comparators'),
}
# Tools whose names hold no `-`: the history scorecard reads `<repo>-<engine>.json` by
# splitting at the last one. codecite's own adapters are what is compared, not a comparator.
TOOLS = tuple(n for n in tools.ADAPTERS if '-' not in n)
TOP = tools.TOP
# The codecite-bench groups a class can fall in (`main.rs`).
GROUPS = ('spec', 'code', 'history')


def scores(outcomes):
    """Recall@1, Recall@10 and MRR over `outcomes`, as codecite-bench's `Scores::of`."""
    ranks = [o['rank'] for o in outcomes]
    n = max(len(ranks), 1)
    return dict(
        queries=len(ranks),
        recall_at_1=sum(1 for r in ranks if r is not None and r <= 1) / n,
        recall_at_10=sum(1 for r in ranks if r is not None and r <= TOP) / n,
        mrr=sum(1 / r for r in ranks if r is not None) / n,
    )


def rank(row):
    """A call's rank, from 1, of the first answer in the tool's first ten distinct files; None
    when it isn't there or the call failed."""
    at = row.get('answer_at')
    return at if row.get('error') is None and at is not None and at <= TOP else None


def outcome(q, row):
    files = (row or {}).get('files') or []
    return {
        'id': q.id,
        'class': q.cls,
        'text': q.text,
        'rank': rank(row) if row else None,
        'top': files[0] if files else None,
    }


def report(tool, version, bench, repo, commit, queries_sha256, outcomes, failures, day):
    """The report: codecite-bench's `--json` shape (engine, classes, groups, all, outcomes) and
    what says where it came from."""
    by_class = {}
    for o in outcomes:
        by_class.setdefault(o['class'], []).append(o)
    groups = {
        g: scores([o for o in outcomes if o['class'].startswith(g)])
        for g in GROUPS
        if any(o['class'].startswith(g) for o in outcomes)
    }
    return dict(
        engine=tool,
        version=version,
        date=day,
        benchmark=bench,
        repo=repo,
        commit=commit,
        queries_sha256=queries_sha256,
        failures=failures,
        classes={c: scores(os_) for c, os_ in sorted(by_class.items())},
        groups=groups,
        all=scores(outcomes),
        outcomes=outcomes,
    )


def sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def run_repo(bench, tool, repo, run_dir, programs, version, day, out):
    """Index `repo` at its pin with `tool` and write its report; returns the report."""
    adapter = tools.ADAPTERS[tool]
    pinned = questions.repos()[repo]
    asked = questions.load(sets={bench}, repos_={repo})
    sbs.make_tree(run_dir, pinned)
    ctx = sbs.context(run_dir, repo, programs)
    status = sbs.index_repo(ctx, [tool], run_dir)
    if status.get(tool):
        raise RuntimeError(f'{repo}: {tool}: {status[tool]}')
    outcomes, failures = [], 0
    for q in asked:
        # A question the tool can't take (a grep tool with no keywords) is a miss.
        if adapter.argv(sbs.query_for(q), ctx) is None:
            outcomes.append(outcome(q, None))
            continue
        row = sbs.call(adapter, q, ctx, keep=True)
        failures += row.get('error') is not None
        outcomes.append(outcome(q, row))
    root, _ = BENCHES[bench]
    data = report(
        tool,
        version,
        bench,
        repo,
        pinned.commit,
        sha256(Path(root) / repo / 'queries.toml'),
        outcomes,
        failures,
        day,
    )
    Path(out).mkdir(parents=True, exist_ok=True)
    path = Path(out) / f'{repo}-{tool}.json'
    path.write_text(json.dumps(data, indent=2) + '\n')
    return data


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    parser.add_argument('--bench', choices=sorted(BENCHES), required=True)
    parser.add_argument('--tool', choices=TOOLS, required=True)
    parser.add_argument(
        '--repo',
        action='append',
        choices=questions.SMALL,
        help='only this repository; repeat for more [default: all five]',
    )
    parser.add_argument('--out', type=Path, help='where reports go [default: per benchmark]')
    parser.add_argument(
        '--run-dir', type=Path, help='work trees and indexes [default: a temporary directory]'
    )
    args = parser.parse_args(argv)
    programs = tools.resolve_programs(extra=sbs.EXTRA_BIN)
    adapter = tools.ADAPTERS[args.tool]
    if adapter.program not in programs:
        parser.error(f'{adapter.program} is not installed')
    version = sbs.versions(programs).get(adapter.program) or 'unknown'
    out = args.out or BENCHES[args.bench][1]
    day = date.today().isoformat()
    with tempfile.TemporaryDirectory(prefix='codecite-comparator-') as scratch:
        run_dir = sbs.own_run_dir(args.run_dir or scratch)
        for repo in args.repo or questions.SMALL:
            data = run_repo(args.bench, args.tool, repo, run_dir, programs, version, day, out)
            print(
                f'{repo}: {args.tool} Recall@10 {data["all"]["recall_at_10"]:.2f} over '
                f'{data["all"]["queries"]} queries, {data["failures"]} failed calls',
                file=sys.stderr,
                flush=True,
            )
    return 0


if __name__ == '__main__':
    sys.exit(main())
