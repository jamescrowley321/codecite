"""Unit tests for bench.py: python3 -m unittest experiments/cli-vs-rg/test_bench.py"""

import os
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bench  # noqa: E402

CTX = dict(rg='/opt/rg', binary='/opt/codecite', corpus='fx', tree='/w/fx')


class Argv(unittest.TestCase):
    def test_every_tool(self):
        q = dict(text='parse_config', **{'class': 'exact-symbol'})
        self.assertEqual(bench.argv('rg-n', q, CTX), ['/opt/rg', '-n', '-w', '-F', '--', 'parse_config'])
        self.assertEqual(bench.argv('rg-l', q, CTX), ['/opt/rg', '-l', '-w', '-F', '--', 'parse_config'])
        self.assertEqual(bench.argv('git-grep', q, CTX),
                         ['git', 'grep', '-n', '-w', '-F', '--', 'parse_config'])
        self.assertEqual(bench.argv('codecite-search', q, CTX),
                         ['/opt/codecite', 'search', 'fx', 'parse_config'])
        self.assertEqual(bench.argv('codecite-grep', q, CTX),
                         ['/opt/codecite', 'grep', 'fx', '-F', 'parse_config'])
        self.assertEqual(bench.argv('codecite-def', q, CTX),
                         ['/opt/codecite', 'def', 'fx', 'parse_config'])
        self.assertEqual(bench.argv('codegraph', q, CTX),
                         ['codegraph', 'query', 'parse_config', '-p', '/w/fx'])

    def test_def_runs_on_symbol_classes_and_misses_only(self):
        for cls in ('exact-symbol', 'ambiguous-symbol', 'miss'):
            self.assertIsNotNone(bench.argv('codecite-def', {'text': 'x', 'class': cls}, CTX))
        for cls in ('rare-term', 'broad-term'):
            self.assertIsNone(bench.argv('codecite-def', {'text': 'x', 'class': cls}, CTX))
            self.assertIsNotNone(bench.argv('rg-n', {'text': 'x', 'class': cls}, CTX))

    def test_unknown_tool(self):
        with self.assertRaises(KeyError):
            bench.argv('ag', {'text': 'x', 'class': 'miss'}, CTX)


class OkCodes(unittest.TestCase):
    def test_codes(self):
        for tool in ('rg-n', 'rg-l', 'git-grep'):
            self.assertEqual(bench.ok_codes(tool), {0, 1})
        # codecite def exits 1 with "the corpus defines no symbol" on a miss.
        self.assertEqual(bench.ok_codes('codecite-def'), {0, 1})
        # codecite search/grep print "no results"/"no matches" and exit 0; so does codegraph.
        for tool in ('codecite-search', 'codecite-grep', 'codegraph'):
            self.assertEqual(bench.ok_codes(tool), {0})


class Stats(unittest.TestCase):
    def test_p95_nearest_rank(self):
        self.assertEqual(bench.p95(list(range(1, 21))), 19)
        self.assertEqual(bench.p95([5.0]), 5.0)
        self.assertEqual(bench.p95([3, 1, 2]), 3)

    def test_p50_median(self):
        self.assertEqual(bench.p50([1, 3, 2]), 2)
        self.assertEqual(bench.p50([1, 2, 3, 4]), 2.5)


class ColdFiles(unittest.TestCase):
    def test_lists_tree_db_sidecars_binary_and_skips_symlinks(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            tree = tmp / 'tree'
            (tree / '.git').mkdir(parents=True)
            (tree / 'src').mkdir()
            (tree / '.git' / 'x').write_text('x')
            (tree / 'src' / 'a.rs').write_text('a')
            os.symlink(tree / 'src' / 'a.rs', tree / 'link.rs')
            db = tmp / 'fx.db'
            db.write_text('db')
            (tmp / 'fx.db-wal').write_text('w')
            binary = tmp / 'codecite'
            binary.write_text('b')
            got = set(bench.cold_files(tree, db, binary))
            self.assertEqual(got, {tree / '.git' / 'x', tree / 'src' / 'a.rs', db,
                                   tmp / 'fx.db-wal', binary})

    def test_no_db(self):
        with tempfile.TemporaryDirectory() as tmp:
            tree = Path(tmp)
            (tree / 'a').write_text('a')
            self.assertEqual(list(bench.cold_files(tree, None, None)), [tree / 'a'])


class ValidateQuestion(unittest.TestCase):
    def test_rules(self):
        v = bench.validate_question
        self.assertIsNone(v('exact-symbol', {'lines': 3, 'files': 2, 'defs': 1, 'def_files': 1}))
        self.assertIsNotNone(v('exact-symbol', {'lines': 3, 'files': 2, 'defs': 0, 'def_files': 0}))
        self.assertIsNone(v('ambiguous-symbol', {'lines': 9, 'files': 4, 'defs': 2, 'def_files': 2}))
        # two definitions in one file are not ambiguous across files
        self.assertIsNotNone(v('ambiguous-symbol', {'lines': 9, 'files': 4, 'defs': 2, 'def_files': 1}))
        self.assertIsNone(v('rare-term', {'lines': 1, 'files': 1}))
        self.assertIsNone(v('rare-term', {'lines': 20, 'files': 3}))
        self.assertIsNotNone(v('rare-term', {'lines': 0, 'files': 0}))
        self.assertIsNotNone(v('rare-term', {'lines': 21, 'files': 3}))
        self.assertIsNone(v('broad-term', {'lines': 200, 'files': 30}))
        self.assertIsNotNone(v('broad-term', {'lines': 199, 'files': 30}))
        self.assertIsNone(v('miss', {'lines': 0, 'files': 0}))
        self.assertIsNotNone(v('miss', {'lines': 1, 'files': 1}))

    def test_frozen_rare_terms_keep_their_source_stratum(self):
        # experiments/fts-tuning draws rare terms from 1-200 matches, so a frozen label holds
        # there; a hand-picked history rare term still needs 1-20 lines.
        v = bench.validate_question
        self.assertIsNone(v('rare-term', {'lines': 103, 'files': 40}, frozen=True))
        self.assertIsNone(v('rare-term', {'lines': 200, 'files': 40}, frozen=True))
        self.assertIsNotNone(v('rare-term', {'lines': 201, 'files': 40}, frozen=True))
        self.assertIsNotNone(v('rare-term', {'lines': 0, 'files': 0}, frozen=True))
        self.assertIsNotNone(v('rare-term', {'lines': 37, 'files': 34}))

    def test_frozen_symbol_labels_skip_the_def_rule(self):
        # Large-repository symbols come from queries.json, already source-verified: no defs count.
        self.assertIsNone(bench.validate_question('exact-symbol', {'lines': 3, 'files': 1}))

    def test_unknown_class(self):
        self.assertIsNotNone(bench.validate_question('behaviour', {'lines': 3, 'files': 1}))

    def test_question_file_shape(self):
        data = bench.load_questions()
        self.assertEqual(set(data['repos']), set(bench.REPOS))
        for name, repo in data['repos'].items():
            self.assertIn(repo['source'], ('local', 'history'))
            self.assertRegex(repo['commit'], '^[0-9a-f]{40}$')
            ids = [q['id'] for q in repo['questions']]
            self.assertEqual(len(ids), len(set(ids)), name)
            for q in repo['questions']:
                self.assertIn(q['class'], bench.CLASSES)
                self.assertEqual(len(q['text'].split()), 1, q['id'])


def git(*args, cwd):
    import subprocess
    env = dict(os.environ, GIT_AUTHOR_NAME='t', GIT_AUTHOR_EMAIL='t@t', GIT_COMMITTER_NAME='t',
               GIT_COMMITTER_EMAIL='t@t')
    return subprocess.run(['git', *args], cwd=cwd, env=env, check=True, capture_output=True,
                          text=True).stdout.strip()


class Prepare(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.clone = self.root / 'clones' / 'fx'
        self.clone.mkdir(parents=True)
        git('init', '-q', cwd=self.clone)
        (self.clone / 'lib.rs').write_text('pub fn parse_config() {}\n')
        git('add', 'lib.rs', cwd=self.clone)
        git('commit', '-q', '-m', 'one', cwd=self.clone)
        self.first = git('rev-parse', 'HEAD', cwd=self.clone)
        (self.clone / 'lib.rs').write_text('pub fn parse_config() {}\npub fn later() {}\n')
        git('commit', '-q', '-am', 'two', cwd=self.clone)
        self.run_dir = self.root / 'run'

    def tearDown(self):
        self.tmp.cleanup()

    def test_tree_is_detached_at_the_pin(self):
        tree = bench.make_tree(self.clone, self.run_dir, 'fx', self.first)
        self.assertEqual(tree, self.run_dir / 'trees' / 'fx')
        self.assertEqual(git('rev-parse', 'HEAD', cwd=tree), self.first)
        self.assertEqual((tree / 'lib.rs').read_text(), 'pub fn parse_config() {}\n')
        self.assertEqual(git('status', '--porcelain', cwd=tree), '')
        # The primary clone is untouched.
        self.assertNotEqual(git('rev-parse', 'HEAD', cwd=self.clone), self.first)
        # Rerunning reuses the tree.
        self.assertEqual(bench.make_tree(self.clone, self.run_dir, 'fx', self.first), tree)

    def test_refuses_a_clone_without_the_commit(self):
        with self.assertRaises(SystemExit) as caught:
            bench.make_tree(self.clone, self.run_dir, 'fx', 'f' * 40)
        self.assertIn('lacks commit', str(caught.exception))
        self.assertFalse((self.run_dir / 'trees' / 'fx').exists())

    def test_manifest_is_a_local_source_named_for_the_repo(self):
        tree = bench.make_tree(self.clone, self.run_dir, 'fx', self.first)
        path = bench.write_manifest(self.run_dir, 'fx', tree, use='adapt')
        self.assertEqual(path, self.run_dir / 'manifests' / 'fx.toml')
        import tomllib
        manifest = tomllib.loads(path.read_text())
        self.assertEqual(manifest, {'name': 'fx', 'source': [
            {'kind': 'local', 'name': 'fx', 'path': str(tree), 'use': 'adapt'}]})

    def test_clone_for(self):
        roots = dict(local=Path('/l'), history=Path('/h'))
        self.assertEqual(bench.clone_for('linux', {'source': 'local'}, roots), Path('/l/linux'))
        self.assertEqual(bench.clone_for('codecite', {'source': 'history'}, roots),
                         Path('/h/codecite'))

    def test_prepare_no_index(self):
        data = {'repos': {'fx': {'source': 'local', 'commit': self.first, 'questions': []}}}
        bench.prepare(self.run_dir, data, ['fx'], roots=dict(local=self.root / 'clones'),
                      binary=None, index=False)
        self.assertTrue((self.run_dir / 'trees' / 'fx' / 'lib.rs').is_file())
        self.assertTrue((self.run_dir / 'manifests' / 'fx.toml').is_file())
        self.assertFalse((self.run_dir / 'results' / 'index.jsonl').exists())


def call(tool, cls, state, ms, rnd=1, bytes_=100, repo='fx', qid='q'):
    return dict(repo=repo, id=qid, tool=tool, state=state, round=rnd, ms=ms, bytes=bytes_,
                lines=1, exit=0, **{'class': cls})


class Summarize(unittest.TestCase):
    CALLS = [
        call('rg-n', 'exact-symbol', 'warm', 4.0, bytes_=50),
        call('codecite-search', 'exact-symbol', 'warm', 9.0, bytes_=400),
        call('codecite-def', 'exact-symbol', 'warm', 6.0, bytes_=80),
        # Round 0 is untimed: never in a summary.
        call('rg-n', 'exact-symbol', 'warm', 900.0, rnd=0),
    ]

    def test_table_and_rg_wins(self):
        self.assertEqual(bench.summarize_calls(self.CALLS), '\n'.join([
            '## fx',
            '',
            '| tool | state | calls | p50 ms | p95 ms | median bytes |',
            '| --- | --- | ---: | ---: | ---: | ---: |',
            '| rg-n | warm | 1 | 4.0 | 4.0 | 50 |',
            '| codecite-search | warm | 1 | 9.0 | 9.0 | 400 |',
            '| codecite-def | warm | 1 | 6.0 | 6.0 | 80 |',
            '',
            'Where rg or git grep has a lower p50 than every codecite command:',
            '',
            '- exact-symbol, warm: rg-n 4.0 ms; best codecite codecite-def 6.0 ms',
            '',
        ]))

    def test_no_wins(self):
        calls = [call('rg-n', 'miss', 'cold', 8.0), call('codecite-grep', 'miss', 'cold', 5.0)]
        text = bench.summarize_calls(calls)
        self.assertIn('| rg-n | cold | 1 | 8.0 | 8.0 | 100 |', text)
        self.assertIn('Where rg or git grep has a lower p50 than every codecite command: none.',
                      text)

    def test_repos_in_bench_order_and_states_warm_then_cold(self):
        calls = [call('rg-n', 'miss', 'cold', 2.0, repo='linux'),
                 call('rg-n', 'miss', 'warm', 1.0, repo='linux'),
                 call('rg-n', 'miss', 'warm', 1.0, repo='codecite')]
        text = bench.summarize_calls(calls)
        self.assertLess(text.index('## codecite'), text.index('## linux'))
        self.assertLess(text.index('| rg-n | warm |', text.index('## linux')),
                        text.index('| rg-n | cold |'))


class Plan(unittest.TestCase):
    QUESTIONS = [{'id': 'a', 'text': 'x', 'class': 'rare-term'},
                 {'id': 'b', 'text': 'y', 'class': 'exact-symbol'}]

    def test_pairs_skip_def_on_terms(self):
        pairs = bench.pairs(self.QUESTIONS)
        self.assertEqual(len(pairs), 2 * len(bench.TOOLS) - 1)
        self.assertNotIn(('a', 'codecite-def'), {(q['id'], t) for q, t in pairs})

    def test_round_order_is_shuffled_and_reproducible(self):
        pairs = bench.pairs(self.QUESTIONS)
        one = bench.round_order(pairs, 'fx', 'warm', 1)
        self.assertEqual(one, bench.round_order(pairs, 'fx', 'warm', 1))
        self.assertEqual(sorted(map(repr, one)), sorted(map(repr, pairs)))
        self.assertNotEqual([bench.round_order(pairs, 'fx', 'warm', r) for r in range(1, 5)],
                            [pairs] * 4)


class RunCall(unittest.TestCase):
    def test_measures_bytes_lines_and_exit(self):
        with tempfile.TemporaryDirectory() as tmp:
            got = bench.run_call(['printf', 'a\\nbb\\n'], cwd=tmp, env=os.environ, evict=None)
            self.assertEqual((got['bytes'], got['lines'], got['exit']), (5, 2, 0))
            self.assertGreater(got['ms'], 0)

    def test_evicts_before_the_call(self):
        seen = []
        with tempfile.TemporaryDirectory() as tmp:
            bench.run_call(['true'], cwd=tmp, env=os.environ, evict=lambda: seen.append(1))
        self.assertEqual(seen, [1])

    def test_evict_files_tolerates_a_vanished_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'a'
            path.write_text('a')
            self.assertEqual(bench.evict_files([path, Path(tmp) / 'gone']), 1)


if __name__ == '__main__':
    unittest.main()
