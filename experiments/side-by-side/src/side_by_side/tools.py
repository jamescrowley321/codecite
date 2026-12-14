"""One small adapter per code-search tool: the command line it takes for one question, and a
parser from what it prints to an ordered list of hits (a file path, and the line range where
the tool prints one).

Written to be imported by other harnesses (experiments/search-speed in #427, codecite-bench
engines in #423), so it holds no benchmark logic: no timing, no scoring, no question sets.

    from side_by_side import tools

    ctx = tools.Context(tree=Path('/work/tree'), corpus='tree', run=Path('/run'),
                        programs=tools.resolve_programs())
    query = tools.Query(text='where are retries backed off', keywords=('retry', 'backoff'))
    adapter = tools.ADAPTERS['codecite-search']
    cmd = adapter.argv(query, ctx)            # None when the tool doesn't take this question
    env = adapter.env(ctx)                    # the environment to run it in, cwd = ctx.tree
    hits = adapter.parse(stdout, ctx.tree)    # [Hit(path, start, end), ...], best first
    tools.files(hits)                         # distinct paths in rank order

Every command runs at the work tree's root with the tool's default output, capped at ten
results where the tool has a cap. Tools that take plain English (codecite search, CodeGraph,
Semble, Codanna, Probe, ck) get the question's text; grep-like tools (rg, git grep, zoekt)
get its keywords (`Query.keywords`); `codecite def` takes only a question that is one symbol
(`Query.symbol`).
"""

import json
import os
import re
import shutil
import sysconfig
from dataclasses import dataclass, field
from pathlib import Path

TOP = 10


@dataclass(frozen=True)
class Hit:
    """One result: a path relative to the work tree, and its lines when the tool gives them."""

    path: str
    start: int | None = None
    end: int | None = None


@dataclass(frozen=True)
class Query:
    """One question as each kind of tool takes it."""

    text: str
    keywords: tuple[str, ...] = ()
    # Set when the whole question is one symbol (`Flag.name_long`, `vfs_read`): `codecite def`
    # takes it, and grep-like tools match its keywords as case-sensitive words.
    symbol: str | None = None


@dataclass(frozen=True)
class Context:
    """Where one repository's calls run. `run` holds tool state outside the tree: codecite's
    data home (`run/data`), CodeGraph's HOME (`run/home`), zoekt's shards (`run/zoekt/<repo>`)."""

    tree: Path
    corpus: str
    run: Path
    programs: dict = field(default_factory=dict)

    def program(self, name):
        if name not in self.programs:
            raise KeyError(f'{name} is not installed')
        return self.programs[name]


def relative(path, tree):
    """A tool's printed path as a path relative to the tree: './x' and '/abs/tree/x' -> 'x'."""
    path = path.strip()
    if path.startswith('/'):
        try:
            return str(Path(path).relative_to(Path(tree)))
        except ValueError:
            try:
                return str(Path(path).resolve().relative_to(Path(tree).resolve()))
            except ValueError:
                return path
    while path.startswith('./'):
        path = path[2:]
    return path


def files(hits, top=None):
    """The distinct paths of `hits`, in the order they first appear; the first `top` if given."""
    seen = []
    for hit in hits:
        if hit.path not in seen:
            seen.append(hit.path)
    return seen[:top] if top else seen


def _int(value):
    return int(value) if value else None


def _matches(pattern, out, tree):
    return [Hit(relative(m['path'], tree), _int(m.groupdict().get('start')),
                _int(m.groupdict().get('end')))
            for m in pattern.finditer(out)]


class Adapter:
    """The base: a tool that takes the question's text and prints one path per line."""

    name = ''
    program = ''
    # What it takes: 'text' (plain English), 'keywords' (grep-like) or 'symbol'.
    takes = 'text'
    # Directories or files the tool writes into the work tree; harnesses keep them out of git.
    writes = ()
    # Exit codes that mean "answered", besides 0 (rg and git grep exit 1 on no match).
    clean_exits = (0,)
    # A memory cap in bytes for one call, or None; a harness applies it.
    memory_limit = None

    def argv(self, query, ctx):
        raise NotImplementedError

    def parse(self, out, tree):
        return [Hit(relative(line, tree)) for line in out.splitlines() if line.strip()]

    def env(self, ctx):
        return dict(os.environ)

    def index_argv(self, ctx):
        """The commands that build its index, run in order at the tree's root; [] if none."""
        return []

    def index_paths(self, ctx):
        """Where its index lives on disk: what a harness sizes, and removes for a fresh build."""
        return []

    def version_argv(self, ctx):
        return [ctx.program(self.program), '--version']

    def model(self, ctx):
        """The embedding model its index was built with, and the Hugging Face revisions of
        the weights it loaded, read from its own files after indexing; None if it has none."""
        return None

    def clean(self, exit_code, stderr):
        """Whether the call answered (a result or a clean miss), from its exit and stderr."""
        return exit_code in self.clean_exits


class CodeciteSearch(Adapter):
    name, program = 'codecite-search', 'codecite'
    # `<corpus>@<sha>:<path>#L<a>-L<b> · <kind> ...`, one hit per line after the header.
    CITATION = re.compile(r'^[^\s@]+@[0-9a-f]+:(?P<path>[^\s#]+?)'
                          r'(?:#L(?P<start>\d+)(?:-L(?P<end>\d+))?)?(?: · |$)', re.M)

    def argv(self, query, ctx):
        # The corpus named explicitly, so a question whose first word names a corpus stays
        # a question; `--` so one that starts with '-' isn't read as an option.
        return [ctx.program('codecite'), 'search', '--limit', str(TOP), '--', ctx.corpus,
                query.text]

    def parse(self, out, tree):
        return _matches(self.CITATION, out, tree)

    def env(self, ctx):
        return dict(os.environ, XDG_DATA_HOME=str(Path(ctx.run) / 'data'))

    def index_argv(self, ctx):
        return [[ctx.program('codecite'), 'index']]

    def index_paths(self, ctx):
        db = Path(ctx.run) / 'data' / 'codecite' / f'{ctx.corpus}.db'
        return [db, db.with_name(db.name + '-wal'), db.with_name(db.name + '-shm')]


class CodeciteDef(CodeciteSearch):
    name = 'codecite-def'
    takes = 'symbol'
    NO_SYMBOL = 'the corpus defines no symbol'

    def argv(self, query, ctx):
        if not query.symbol:
            return None
        return [ctx.program('codecite'), 'def', '--', ctx.corpus, query.symbol]

    def clean(self, exit_code, stderr):
        return exit_code == 0 or (exit_code == 1 and self.NO_SYMBOL in stderr)

    def index_argv(self, ctx):
        return []  # codecite-search's index

    def index_paths(self, ctx):
        return []  # codecite-search's index, counted there


class RgFiles(Adapter):
    """`rg -l`: the files holding any keyword. Its order is rg's own (parallel, unranked)."""

    name, program, takes = 'rg-l', 'rg', 'keywords'
    clean_exits = (0, 1)

    def argv(self, query, ctx):
        if not query.keywords:
            return None
        mode = ['-w'] if query.symbol else ['-i']
        return [ctx.program('rg'), '-l', *mode, '-F',
                *[a for k in query.keywords for a in ('-e', k)]]


class GitGrepFiles(Adapter):
    """`git grep -l`: the tracked files holding any keyword, in path order."""

    name, program, takes = 'git-grep-l', 'git', 'keywords'
    clean_exits = (0, 1)

    def argv(self, query, ctx):
        if not query.keywords:
            return None
        mode = ['-w'] if query.symbol else ['-i']
        return [ctx.program('git'), 'grep', '-l', *mode, '-F',
                *[a for k in query.keywords for a in ('-e', k)]]


class Zoekt(Adapter):
    """zoekt over a trigram index of the tree: any keyword, files in zoekt's ranked order.
    Its CLI has no result cap, so the whole list is printed and the first ten are scored."""

    name, program, takes = 'zoekt', 'zoekt', 'keywords'
    SKIP = '.git,.codegraph,.codanna,.ck,.fastembed_cache'

    @staticmethod
    def index_dir(ctx):
        return Path(ctx.run) / 'zoekt' / Path(ctx.tree).name

    # Characters special to Go's regexp syntax, which zoekt parses every term with.
    REGEXP_SPECIAL = re.compile(r'([\\.+*?()|\[\]{}^$])')

    @classmethod
    def quote(cls, word):
        """`word` as a zoekt quoted term that matches it literally: escaped for the regexp
        parser, then for the quoted string, which drops one level of backslashes before the
        regexp parser sees it (query/parse.go, parseStringLiteral). So `a.b` is `"a\\\\.b"`."""
        return cls.quoted(cls.REGEXP_SPECIAL.sub(r'\\\1', word))

    @staticmethod
    def quoted(pattern):
        return '"' + pattern.replace('\\', '\\\\').replace('"', '\\"') + '"'

    @classmethod
    def word(cls, word):
        """`word` as a whole word, as `rg -w` and `git grep -w` match a symbol: a `\\b` on
        each side that is a word character."""
        return cls.quoted((r'\b' if re.match(r'\w', word) else '')
                          + cls.REGEXP_SPECIAL.sub(r'\\\1', word)
                          + (r'\b' if re.search(r'\w$', word) else ''))

    @classmethod
    def query(cls, query):
        quote = cls.word if query.symbol else cls.quote
        terms = ' or '.join(quote(k) for k in query.keywords)
        return ('case:yes ' if query.symbol else 'case:no ') + f'({terms})'

    def argv(self, query, ctx):
        if not query.keywords:
            return None
        return [ctx.program('zoekt'), '-index_dir', str(self.index_dir(ctx)), '-l',
                self.query(query)]

    def index_argv(self, ctx):
        return [[ctx.program('zoekt-index'), '-disable_ctags', '-ignore_dirs', self.SKIP,
                 '-index', str(self.index_dir(ctx)), '.']]

    def version_argv(self, ctx):
        return None  # zoekt has no version flag; the harness records its Go module version

    def index_paths(self, ctx):
        return [self.index_dir(ctx)]


class CodegraphQuery(Adapter):
    """`codegraph query`: CodeGraph's symbol search, ten results by default."""

    name, program = 'codegraph-query', 'codegraph'
    writes = ('.codegraph/',)
    # A result is `<kind>  <name>` then `  <path>:<line>`.
    LOCATION = re.compile(r'^  (?P<path>\S[^\n]*?):(?P<start>\d+)$', re.M)

    def argv(self, query, ctx):
        return [ctx.program('codegraph'), 'query', '-p', '.', '-l', str(TOP), '--', query.text]

    def parse(self, out, tree):
        return _matches(self.LOCATION, out, tree)

    def env(self, ctx):
        # Under the run's own HOME, quiet and offline, one process with no shared daemon and
        # no per-session dedup (as experiments/search-speed).
        return dict(os.environ, HOME=str(Path(ctx.run) / 'home'), DO_NOT_TRACK='1',
                    CODEGRAPH_NO_UPDATE_CHECK='1', CODEGRAPH_TELEMETRY='0', NO_COLOR='1',
                    CODEGRAPH_NO_DAEMON='1', CODEGRAPH_EXPLORE_DEDUP='0')

    def index_argv(self, ctx):
        return [[ctx.program('codegraph'), 'init', '--yes', '.']]

    def index_paths(self, ctx):
        return [Path(ctx.tree) / '.codegraph']


class CodegraphExplore(CodegraphQuery):
    """`codegraph explore`: the source of the symbols it finds, file by file, at most ten files.
    Each file's block starts `**\\`path\\`**`; its lines are numbered `<n>\\t<text>`."""

    name = 'codegraph-explore'
    FILE = re.compile(r'^\*\*`(?P<path>[^`]+)`\*\*')
    LINE = re.compile(r'^(\d+)\t')

    def argv(self, query, ctx):
        return [ctx.program('codegraph'), 'explore', '-p', '.', '--max-files', str(TOP), '--',
                query.text]

    def parse(self, out, tree):
        hits, current, numbers = [], None, []

        def close():
            if current is not None:
                hits.append(Hit(relative(current, tree), min(numbers, default=None),
                                max(numbers, default=None)))

        for line in out.splitlines():
            m = self.FILE.match(line)
            if m:
                close()
                current, numbers = m['path'], []
                continue
            n = self.LINE.match(line)
            if n and current is not None:
                numbers.append(int(n[1]))
        close()
        return hits

    def index_argv(self, ctx):
        return []  # codegraph-query's index

    def index_paths(self, ctx):
        return []  # codegraph-query's index, counted there


class Semble(Adapter):
    """Semble: static embeddings fused with BM25. Searches code, docs and config (`--content
    all`), since the answers include docs; it prints JSON by default, after any warnings."""

    name, program = 'semble', 'semble'

    def argv(self, query, ctx):
        return [ctx.program('semble'), 'search', '-k', str(TOP), '--content', 'all', '--',
                query.text, '.']

    def parse(self, out, tree):
        # The JSON is the first object that decodes and has `results`; a warning line before
        # it may hold a brace too.
        decoder, start = json.JSONDecoder(), out.find('{')
        if start < 0:
            return []
        while start >= 0:
            try:
                data, _end = decoder.raw_decode(out, start)
            except json.JSONDecodeError:
                data = None
            if isinstance(data, dict) and 'results' in data:
                return [Hit(relative(r['file_path'], tree), r.get('start_line'),
                            r.get('end_line')) for r in data['results']]
            start = out.find('{', start + 1)
        raise ValueError('no JSON results object in its output')

    @staticmethod
    def cache(ctx):
        return Path(ctx.run) / 'semble' / Path(ctx.tree).name

    @staticmethod
    def hf_home():
        return os.environ.get('HF_HOME') or str(Path.home() / '.cache' / 'huggingface')

    def env(self, ctx):
        # Its index cache per repository, so it can be sized; the model stays in the user's
        # Hugging Face cache, so it isn't downloaded again per repository.
        return dict(os.environ, XDG_CACHE_HOME=str(self.cache(ctx)), HF_HOME=self.hf_home())

    def model(self, ctx):
        found = sorted((self.cache(ctx) / 'semble').glob('*/index-*/metadata.json'))
        if not found:
            return None
        meta = json.loads(found[-1].read_text(encoding='utf-8'))
        dense, sparse = meta.get('model_path'), meta.get('sparse_model_path')
        refs = hf_revisions(Path(self.hf_home()) / 'hub')
        return dict(model=dense, sparse_model=sparse,
                    revisions={m: refs[m] for m in (dense, sparse) if m in refs})

    def index_paths(self, ctx):
        return [self.cache(ctx) / 'semble']

    def index_argv(self, ctx):
        # Semble builds and caches its index on the first search of a tree.
        return [[ctx.program('semble'), 'search', '-k', '1', '--content', 'all', '--',
                 'index warm up', '.']]


class Codanna(Adapter):
    """Codanna's semantic search over its symbol index, ten results."""

    name, program = 'codanna', 'codanna'
    # .fastembed_cache is a symlink to ~/.codanna/models: no trailing slash, or git sees it.
    writes = ('.codanna/', '.codannaignore', '.fastembed_cache')
    # `<n>. <name> - <Kind> at <path>:<a>[-<b>] [symbol_id:<id>]`
    RESULT = re.compile(r'^\d+\. .*? at (?P<path>\S+?):(?P<start>\d+)(?:-(?P<end>\d+))?'
                        r' \[symbol_id:', re.M)

    def argv(self, query, ctx):
        return [ctx.program('codanna'), 'mcp', 'semantic_search_with_context', '--args',
                json.dumps(dict(query=query.text, limit=TOP))]

    def parse(self, out, tree):
        return _matches(self.RESULT, out, tree)

    def index_argv(self, ctx):
        init = [] if (Path(ctx.tree) / '.codanna' / 'settings.toml').exists() else \
            [[ctx.program('codanna'), 'init']]
        return init + [[ctx.program('codanna'), 'index', '.']]

    def index_paths(self, ctx):
        # Its index; the embedding model it downloads into .fastembed_cache is not counted.
        return [Path(ctx.tree) / '.codanna' / 'index']

    def model(self, ctx):
        settings = Path(ctx.tree) / '.codanna' / 'settings.toml'
        if not settings.exists():
            return None
        found = re.search(r'^model\s*=\s*"([^"]+)"', settings.read_text(encoding='utf-8'), re.M)
        return dict(model=found[1] if found else None,
                    revisions=hf_revisions(Path(ctx.tree) / '.fastembed_cache'))


class Probe(Adapter):
    """Probe: ripgrep plus tree-sitter plus BM25 at query time, no index; ten results."""

    name, program = 'probe', 'probe'
    # One plain-English question took Probe to 24 GB and a kill by the kernel; capped at
    # 8 GiB of RAM it is killed at the cap instead, scored as a failure.
    memory_limit = 8 << 30
    BLOCK = re.compile(r'^File: (?P<path>.+)\nLines: (?P<start>\d+)(?:-(?P<end>\d+))?', re.M)

    def argv(self, query, ctx):
        return [ctx.program('probe'), 'search', '--max-results', str(TOP), '--', query.text,
                '.']

    def parse(self, out, tree):
        return _matches(self.BLOCK, out, tree)


class Ck(Adapter):
    """ck's hybrid search (BM25 and embeddings, fused), ten results, in the JSONL its help
    recommends for agents (its default text output is coloured even into a pipe)."""

    name, program = 'ck', 'ck'
    writes = ('.ck/', '.ckignore')

    def argv(self, query, ctx):
        return [ctx.program('ck'), '--hybrid', '--topk', str(TOP), '--jsonl', '--', query.text,
                '.']

    def parse(self, out, tree):
        hits = []
        for line in out.splitlines():
            if not line.startswith('{'):
                continue
            row = json.loads(line)
            span = row.get('span') or {}
            hits.append(Hit(relative(row['path'], tree), span.get('line_start'),
                            span.get('line_end')))
        return hits

    def index_argv(self, ctx):
        return [[ctx.program('ck'), '--index', '.']]

    def index_paths(self, ctx):
        return [Path(ctx.tree) / '.ck']

    def model(self, ctx):
        manifest = Path(ctx.tree) / '.ck' / 'manifest.json'
        if not manifest.exists():
            return None
        name = json.loads(manifest.read_text(encoding='utf-8')).get('embedding_model')
        return dict(model=name,
                    revisions=hf_revisions(Path.home() / '.cache' / 'ck' / 'models'))


def hf_revisions(cache):
    """{repo id: revision} for every model in a Hugging Face-layout cache directory
    (`models--<org>--<name>/refs/main`)."""
    found = {}
    for ref in sorted(Path(cache).glob('models--*/refs/main')):
        repo = ref.parent.parent.name.removeprefix('models--').replace('--', '/')
        found[repo] = ref.read_text(encoding='utf-8').strip()
    return found


ADAPTERS = {a.name: a for a in (CodeciteSearch(), CodeciteDef(), RgFiles(), GitGrepFiles(),
                                Zoekt(), CodegraphQuery(), CodegraphExplore(), Semble(),
                                Codanna(), Probe(), Ck())}
# Every program an adapter runs, including the ones only an index step needs.
PROGRAMS = ('codecite', 'rg', 'git', 'zoekt', 'zoekt-index', 'codegraph', 'semble', 'codanna',
            'probe', 'ck')


def find_program(name, extra=()):
    """An executable by name: this environment's scripts directory first (where the ripgrep
    wheel puts rg), then `extra` directories, then PATH; None when it isn't installed."""
    for path in (sysconfig.get_path('scripts'), *map(str, extra), None):
        found = shutil.which(name, path=path)
        if found:
            return str(Path(found).resolve())
    return None


def resolve_programs(overrides=None, extra=()):
    """{program: absolute path} for every installed program; `overrides` wins."""
    found = {name: find_program(name, extra) for name in PROGRAMS}
    found.update(overrides or {})
    return {k: v for k, v in found.items() if v}
