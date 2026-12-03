#!/usr/bin/env python3
"""Count how often phase 1's pre-cut proves its answer, per corpus and class (#342).

Runs every query of `../fts-tuning/queries.json` once, warm and with its path
filter when it has one, with a probe binary built from `precut-probe.patch`:
it reads the pre-cut factor from `PROBE_FACTOR` and prints `PROBE phase1=<Full|Empty|Complete|Proved>` on
stderr. `Empty` means nothing matched, so nothing was scored; `Full` means the
full statement ran, because the cut could not be proved or because a filter
(language, path, `only`) or too many boosted names skipped it.
Prints a Markdown table per factor.
"""

import argparse
import collections
import json
import os
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
LABELS = HERE.parent / 'fts-tuning/queries.json'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('run_dir', type=Path, help='a run_index.py run directory')
    parser.add_argument('--binary', type=Path, required=True, help='probe binary')
    parser.add_argument('--factor', type=int, action='append', required=True)
    args = parser.parse_args()
    run = args.run_dir.resolve(strict=True)
    labels = json.loads(LABELS.read_text())['corpora']
    for factor in args.factor:
        counts = collections.defaultdict(collections.Counter)
        for corpus, queries in labels.items():
            env = dict(os.environ, PROBE_FACTOR=str(factor),
                       XDG_DATA_HOME=str(run / 'data' / f'{corpus}-1'),
                       XDG_CACHE_HOME=str(run / 'cache'))
            for q in queries:
                command = [args.binary, 'search', corpus, q['text'], '--limit', '10', '--json']
                if q.get('path'):
                    command += ['--path', q['path']]
                result = subprocess.run(command, env=env, capture_output=True, text=True,
                                        check=True)
                hows = [line.split('=', 1)[1] for line in result.stderr.splitlines()
                        if line.startswith('PROBE phase1=')]
                how = hows[0] if hows else 'miss'
                counts[(corpus, q['class'])][how] += 1
        print(f'\n### Factor {factor}\n')
        print('| Corpus | Class | Queries | Empty | Complete | Proved | Full | Miss |')
        print('| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |')
        for (corpus, cls), c in sorted(counts.items()):
            print(f"| {corpus} | {cls} | {sum(c.values())} | {c['Empty']} | {c['Complete']} "
                  f"| {c['Proved']} | {c['Full']} | {c['miss']} |")
        total = collections.Counter()
        for c in counts.values():
            total.update(c)
        print(f"| all | all | {sum(total.values())} | {total['Empty']} | {total['Complete']} "
              f"| {total['Proved']} | {total['Full']} | {total['miss']} |")


if __name__ == '__main__':
    main()
