"""What each tool needs to see a change: the one step side-by-side's adapters lack.

Each tool is updated through its own CLI, the way its documentation says to keep an index
current, at its defaults:

- incremental: the tool's own update command, which reads only what changed (codecite
  `index`, CodeGraph `sync`, ck `--index`, Codanna `index` without `--force`).
- on search: the tool notices the change when it is next asked (Semble rebuilds its cache on
  a search of a changed tree); the update step is a search, as its index step is.
- rebuild: the tool has no incremental path from the CLI; its index is built again (zoekt's
  `zoekt-index` over a directory).
- none: the tool reads the tree on every call (rg, git grep, Probe), always fresh.

A watcher (CodeGraph's daemon, Codanna's `serve --watch`) is not measured: its work on a
change is the same update, plus a debounce, run by a resident process.
"""

from dataclasses import dataclass

from side_by_side import tools


@dataclass(frozen=True)
class Update:
    kind: str          # 'incremental', 'on search', 'rebuild' or 'none'
    note: str = ''

    def argv(self, adapter, ctx):
        """The commands that bring the tool's index up to date, in order; [] when none."""
        if self.kind == 'none':
            return []
        name = adapter.name
        if name == 'codecite-search':
            return [[ctx.program('codecite'), 'index']]
        if name == 'codegraph-query':
            return [[ctx.program('codegraph'), 'sync', '.']]
        if name == 'ck':
            return [[ctx.program('ck'), '--index', '.']]
        if name == 'codanna':
            return [[ctx.program('codanna'), 'index', '.']]
        # semble (a warm-up search) and zoekt (a full rebuild): the index step itself.
        return adapter.index_argv(ctx)


UPDATES = {
    'codecite-search': Update('incremental', '`codecite index`: unchanged files are skipped'),
    'codegraph-query': Update('incremental', '`codegraph sync`'),
    'ck': Update('incremental', '`ck --index .`'),
    'codanna': Update('incremental', '`codanna index .` without --force'),
    'semble': Update('on search', 'the next search rebuilds its cache'),
    'zoekt': Update('rebuild', '`zoekt-index` builds the shard again'),
    'rg-l': Update('none'),
    'git-grep-l': Update('none'),
    'probe': Update('none'),
}
# Tools that answer from another's index, and are brought up to date with it.
SHARED = {'codecite-def': 'codecite-search', 'codegraph-explore': 'codegraph-query'}
TOOLS = tuple(tools.ADAPTERS)


def base(name):
    return SHARED.get(name, name)


def update_for(name):
    return UPDATES[base(name)]


def updaters(names):
    """The tools whose update runs for `names`: each base tool once, codecite last, so its
    freshness snapshot sees every other tool's writes into the tree (as side-by-side's index
    step)."""
    out = []
    for n in names:
        b = base(n)
        if b not in out and UPDATES[b].kind != 'none':
            out.append(b)
    return sorted(out, key=lambda n: n.startswith('codecite'))
