"""Regenerate the examples in codecite's docs from real runs.

    uv run docs_examples.py build [--linux ~/repos/linux]   # binary, clones, SCIP, indexes
    uv run docs_examples.py run                             # every example, and the numbers
    uv run docs_examples.py check                           # docs against the outputs

`build` and `run` work in a private run directory (`~/.cache/codecite-docs-examples/`
by default) and point codecite's data and cache homes inside it, so they never read or
write the default data directory. Run them by hand; CI never does. See README.md.
"""

import difflib
import hashlib
import json
import os
import re
import shlex
import shutil
import sqlite3
import subprocess
import sys
import sysconfig
import time
import tomllib
from dataclasses import dataclass
from pathlib import Path

import click

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
OUTPUT = HERE / 'output'
EXAMPLES = HERE / 'examples.toml'
SITE_JSON = REPO / 'website' / 'src' / 'data' / 'examples.json'
BINARY = REPO / 'target' / 'release' / 'codecite'
DEFAULT_RUN = Path.home() / '.cache' / 'codecite-docs-examples'
DEFAULT_LINUX = Path.home() / 'repos' / 'linux'
DEFAULT_KEYCLOAK = Path.home() / 'repos' / 'keycloak'

# #255's pin, so the examples line up with experiments/fts-tuning and
# experiments/retrieval-generalization.
LINUX_PIN = '7d0a66e4bb9081d75c82ec4957c50034cb0ea449'
RIPGREP_URL = 'https://github.com/BurntSushi/ripgrep'
RIPGREP_PIN = '669cb4c755db20b26c3af3d923c042ae224c7496'  # tag 16.0.0
# The commit the README's quick start indexes: codecite's own source.
CODECITE_PIN = '18975fee4cced56cfe447d0e17db9e29f17baa4f'
# The Keycloak checkout whose CodeGraph index the `codegraph` examples read in place.
KEYCLOAK_PIN = 'd0284ffeb094f3b1e8b2c5a528d2d1c6314a33b1'
# A few files that show house rules and `cite check`.
SHOP = HERE / 'shop'

# The only corpora an output may name. The default data directory holds others,
# which must never reach a doc.
CORPORA = ('linux', 'ripgrep', 'codecite', 'shop', 'keycloak')
TOOLS = ('codecite', 'rg')
LEAKS = ('/home/', '/Users/', '/tmp/', '/private/var/', '.cache/codecite-docs-examples')
MARKER = re.compile(r'^<!-- example: ([a-z0-9-]+) -->$')
FENCE = re.compile(r'^(`{3,})')


class LeakError(click.ClickException):
    """An output holds a host path."""


@dataclass(frozen=True)
class Example:
    name: str
    corpus: str
    argv: list[str]
    tool: str = 'codecite'
    max_lines: int | None = None
    source: str | None = None  # `from`: "<example>:first_citation"
    exit: int = 0  # the exit code the command must end with


# Paths in the run directory.

def data_dir(run_dir: Path) -> Path:
    return run_dir / 'data'


def corpus_db(run_dir: Path, corpus: str) -> Path:
    return data_dir(run_dir) / 'codecite' / f'{corpus}.db'


def env_for(run_dir: Path) -> dict[str, str]:
    """codecite's and rg's environment: data and cache homes in the run directory, and
    no CODECITE_* setting or ripgrep config from the caller's shell."""
    env = {k: v for k, v in os.environ.items()
           if not k.startswith('CODECITE_') and k != 'RIPGREP_CONFIG_PATH'}
    env['XDG_DATA_HOME'] = str(data_dir(run_dir))
    env['XDG_CACHE_HOME'] = str(run_dir / 'cache')
    return env


def find_tool(name: str) -> str:
    """An executable by name: this environment's scripts directory first (where the
    ripgrep wheel puts rg), then PATH. Python resolves it, so no shell function or alias
    stands in. Symlinks are kept: rustup's proxies choose the tool by the name they are
    run as."""
    scripts = sysconfig.get_path('scripts')
    for path in (shutil.which(name, path=scripts), shutil.which(name)):
        if path:
            return str(Path(path).absolute())
    raise click.ClickException(f'{name} is not installed (looked in {scripts} and on PATH)')


# Outputs.

def sanitise(text: str, run_dir: Path, extra: list[Path] = ()) -> str:
    """The run directory's data home becomes `~/.local/share`, where codecite keeps
    corpora by default; any other host path left is an error: the well-known ones, the
    home directory, the run directory and any `extra` path, such as the Linux checkout."""
    text = text.replace(str(data_dir(run_dir)), '~/.local/share')
    for leak in LEAKS:
        if leak in text:
            line = next(line for line in text.splitlines() if leak in line)
            raise LeakError(f'output holds a host path ({leak!r}): {line}')
    for path, needs_child in host_paths(run_dir, extra):
        end = '(?=/)' if needs_child else r'(?![\w-])(?!\.[\w-])'
        found = re.search(rf'(?<![\w./~-]){re.escape(path)}{end}', text)
        if found:
            line = next(line for line in text.splitlines() if found.group(0) in line)
            raise LeakError(f'output holds a host path ({path!r}): {line}')
    return text


def host_paths(run_dir: Path, extra) -> list[tuple[str, bool]]:
    """This host's own paths, matched only where a path starts: never `/`, so a root
    home or a checkout at `/linux` can't flag `include/linux/fs.h`. The home counts only
    when the run or a checkout is under it, so HOME=/root can't flag kernel source
    that names "/root". The home matches only with a path under it (`/root/...`),
    since kernel source can quote a bare `"/root"`. Each is (path, needs_child)."""
    try:
        home = Path.home()
    except RuntimeError:  # HOME unset
        home = None
    work = [run_dir, *extra]
    homes = [home] if home and any(p.is_relative_to(home) for p in work) else []
    paths = [(str(p), True) for p in homes] + [(str(p), False) for p in work]
    return [(p, child) for p, child in paths if p.startswith('/') and p.rstrip('/')]


def cut(text: str, max_lines: int | None) -> str:
    lines = text.splitlines()
    if max_lines is None or len(lines) <= max_lines:
        return '\n'.join(lines)
    return '\n'.join([*lines[:max_lines], '…'])


def shown(tool: str, argv: list[str]) -> str:
    """The command as the docs print it: words with spaces in double quotes, anything
    the shell would read in single quotes."""
    words = []
    for arg in argv:
        if re.fullmatch(r'[\w ./,-]+', arg) and ' ' in arg:
            words.append(f'"{arg}"')
        else:
            words.append(shlex.quote(arg))
    return '$ ' + ' '.join([tool, *words])


def first_citation(stdout: str) -> str:
    """The citation that starts the first hit, as a reader would paste it."""
    for line in stdout.splitlines():
        head = line.split(' · ', 1)[0]
        if re.fullmatch(r'[\w.-]+@[0-9a-f]+:\S+', head):
            return head
    raise click.ClickException('no citation in the output')


# examples.toml.

def named_corpus(argv: list[str]) -> str | None:
    """The corpus a codecite command names. `graph callers` and `cite check` name it after
    their subcommand; `codegraph` names none and always reads Keycloak's index."""
    if argv[0] == 'codegraph':
        return 'keycloak'
    at = 2 if argv[0] == 'graph' or argv[:2] == ['cite', 'check'] else 1
    return argv[at] if len(argv) > at else None


def load_examples(path: Path) -> list[Example]:
    raw = tomllib.loads(path.read_text())
    examples: list[Example] = []
    seen: set[str] = set()
    for entry in raw.get('example', []):
        name = entry.get('name', '')
        if not re.fullmatch(r'[a-z0-9-]+', name) or name in seen:
            raise click.ClickException(f'{path.name}: bad or repeated example name {name!r}')
        corpus = entry.get('corpus')
        if corpus not in CORPORA:
            raise click.ClickException(
                f'{name}: corpus {corpus!r} is not one of {", ".join(CORPORA)}')
        tool = entry.get('tool', 'codecite')
        if tool not in TOOLS:
            raise click.ClickException(f'{name}: unknown tool {tool!r}')
        argv = entry.get('argv')
        if not isinstance(argv, list) or not argv or not all(isinstance(a, str) for a in argv):
            raise click.ClickException(f'{name}: argv must be a non-empty list of strings')
        if tool == 'codecite' and named_corpus(argv) is None:
            raise click.ClickException(f'{name}: argv {argv!r} names no corpus')
        max_lines = entry.get('max_lines')
        if max_lines is not None and (type(max_lines) is not int or max_lines <= 0):
            raise click.ClickException(f'{name}: max_lines must be a positive integer')
        if tool == 'codecite':
            named = named_corpus(argv)
            if named != corpus:
                raise click.ClickException(f'{name}: runs on {named!r}, not its corpus {corpus!r}')
        source = entry.get('from')
        if source is not None:
            ref, _, what = source.partition(':')
            if ref not in seen or what != 'first_citation':
                raise click.ClickException(
                    f'{name}: from {source!r} must name an earlier example and first_citation')
            if '{citation}' not in argv:
                raise click.ClickException(f'{name}: a `from` example needs {{citation}} in argv')
        code = entry.get('exit', 0)
        if type(code) is not int:
            raise click.ClickException(f'{name}: exit must be an integer')
        examples.append(Example(name, corpus, argv, tool, max_lines, source, code))
        seen.add(name)
    return examples


# Docs.

def parse_markers(doc: str) -> list[tuple[str, str, int]]:
    """Each `<!-- example: <name> -->` with the body of the fenced block right after it,
    and the marker's line number."""
    lines = doc.splitlines()
    found = []
    for i, line in enumerate(lines):
        marker = MARKER.match(line.strip())
        if not marker:
            continue
        fence = FENCE.match(lines[i + 1]) if i + 1 < len(lines) else None
        if not fence:
            raise ValueError(f'line {i + 1}: example marker not followed by a fenced block')
        body = []
        for j in range(i + 2, len(lines)):
            # CommonMark: a closing fence may be indented up to three spaces.
            expanded = lines[j].expandtabs(4)
            indent = len(expanded) - len(expanded.lstrip(' '))
            closing = lines[j].strip()
            if indent < 4 and closing.startswith(fence.group(1)) and not closing.strip('`'):
                break
            body.append(lines[j])
        else:
            raise ValueError(f'line {i + 1}: fenced block never closes')
        found.append((marker.group(1), '\n'.join(body), i + 1))
    return found


def check_docs(docs: list[Path], outputs: Path) -> list[str]:
    problems = []
    for doc in docs:
        try:
            markers = parse_markers(doc.read_text())
        except ValueError as err:
            problems.append(f'{doc}: {err}')
            continue
        for name, body, line in markers:
            out = outputs / f'{name}.txt'
            if not out.is_file():
                problems.append(f'{doc}:{line}: no example named {name!r} in {outputs}')
                continue
            want = out.read_text().rstrip('\n')
            if body != want:
                diff = '\n'.join(difflib.unified_diff(
                    body.splitlines(), want.splitlines(), f'{doc}:{line}', f'output/{name}.txt',
                    lineterm=''))
                problems.append(f'{doc}:{line}: example {name!r} differs from its output\n{diff}')
    return problems


def site_data(outputs: Path) -> dict:
    examples = {p.stem: p.read_text().rstrip('\n') for p in sorted(outputs.glob('*.txt'))}
    numbers = json.loads((outputs / 'numbers.json').read_text())
    return {'examples': examples, 'numbers': numbers}


def check_site(site: Path, outputs: Path) -> list[str]:
    if not site.is_file():
        return [f'{site.name}: missing; run `uv run docs_examples.py run`']
    if json.loads(site.read_text()) != site_data(outputs):
        return [f'{site.name}: differs from {outputs}; run `uv run docs_examples.py run`']
    return []


def default_docs() -> list[Path]:
    return [REPO / 'README.md', *sorted((REPO / 'docs').glob('*.md'))]


# build.

def check_checkout(path: Path, pin: str, what: str | None = None) -> None:
    """A checkout must be at the pin and clean; it is never changed here."""
    if not (path / '.git').exists():
        raise click.ClickException(f'{path} is not a git checkout{f" of {what}" if what else ""}')
    head = subprocess.run(['git', '-C', str(path), 'rev-parse', 'HEAD'],
                          capture_output=True, text=True, check=True).stdout.strip()
    if head != pin:
        raise click.ClickException(f'{path} is at {head}, expected {pin}')
    status = subprocess.run(
        ['git', '-C', str(path), 'status', '--porcelain', '--untracked-files=all'],
        capture_output=True, text=True, check=True).stdout
    if status.strip():
        raise click.ClickException(f'{path} is not clean:\n{status[:2000]}')


def check_linux(path: Path, pin: str) -> None:
    """The Linux checkout must be at the pin and clean."""
    check_checkout(path, pin, 'Linux')


def git_or_fail(*args: str) -> None:
    done = subprocess.run(['git', *args], capture_output=True, text=True)
    if done.returncode != 0:
        raise click.ClickException(f'git {" ".join(args)} failed: {done.stderr.strip()}')


def clone_at(url: str, dest: Path, pin: str) -> None:
    """`dest` checked out at `pin`, cloning it or fetching a pin it lacks."""
    if not (dest / '.git').exists():
        git_or_fail('clone', '--quiet', '--no-checkout', url, str(dest))
    has_pin = subprocess.run(['git', '-C', str(dest), 'cat-file', '-e', f'{pin}^{{commit}}'],
                             capture_output=True).returncode == 0
    if not has_pin:
        git_or_fail('-C', str(dest), 'fetch', '--quiet', url, pin)
    git_or_fail('-C', str(dest), 'checkout', '--quiet', '--force', '--detach', pin)
    check_checkout(dest, pin)


def prepare_ripgrep(run_dir: Path) -> None:
    clone_at(RIPGREP_URL, run_dir / 'ripgrep', RIPGREP_PIN)


def prepare_codecite(run_dir: Path) -> None:
    clone_at(str(REPO), run_dir / 'codecite', CODECITE_PIN)


def prepare_shop(run_dir: Path) -> None:
    """The demo repository, committed with a fixed author and date so its commit, and so
    every citation into it, is the same on every build. `notes.md`, which git ignores
    because it names that commit, cites one file that exists and one that doesn't."""
    shop = run_dir / 'shop'
    shutil.rmtree(shop, ignore_errors=True)
    shutil.copytree(SHOP, shop)
    who = {f'GIT_{role}_{key}': value for role in ('AUTHOR', 'COMMITTER') for key, value in
           (('NAME', 'codecite'), ('EMAIL', 'codecite@example.com'),
            ('DATE', '2026-01-01T00:00:00Z'))}
    env = {k: v for k, v in os.environ.items() if not k.startswith('GIT_')} | who | {
        'GIT_CONFIG_GLOBAL': os.devnull, 'GIT_CONFIG_NOSYSTEM': '1'}

    def git(*args: str) -> str:
        return subprocess.run(['git', '-C', str(shop), *args], env=env, check=True,
                              capture_output=True, text=True).stdout.strip()

    git('init', '--quiet', '--initial-branch=main')
    git('add', '.')
    git('commit', '--quiet', '--message', 'shop')
    commit = git('rev-parse', '--short=12', 'HEAD')
    (shop / '.git' / 'info' / 'exclude').write_text('notes.md\n')
    (shop / 'notes.md').write_text(
        f'The sync is in `shop@{commit}:app/api/handlers/partner.py#L4-L5`.\n'
        f'The old one was `shop@{commit}:app/gone.py#L1-L4`.\n')
    (run_dir / 'corpora').mkdir(exist_ok=True)
    (run_dir / 'corpora' / 'shop.toml').write_text(
        manifest('shop', shop) + '\n[[source]]\nkind = "guidance"\nname = "house-rules"\n'
        f'path = {json.dumps(str(shop / "house-rules.md"))}\naliases = ["House Rules"]\n')


def rust_analyzer(cwd: Path) -> list[str]:
    """rust-analyzer as it runs in `cwd`. A repository's rust-toolchain.toml can select a
    toolchain without it, so fall back to the stable toolchain's."""
    direct = [find_tool('rust-analyzer')]
    probe = subprocess.run([*direct, '--version'], cwd=cwd, capture_output=True, text=True)
    if probe.returncode == 0:
        return direct
    return [find_tool('rustup'), 'run', 'stable', 'rust-analyzer']


def scip_path(run_dir: Path, pin: str) -> Path:
    """The cached SCIP index for one ripgrep pin, so a new pin never reuses an old one."""
    return run_dir / f'ripgrep-{pin[:12]}.scip'


def ripgrep_scip(run_dir: Path) -> tuple[Path, str]:
    """A SCIP index of the ripgrep clone, kept outside the checkout, and its sha256."""
    clone, scip = run_dir / 'ripgrep', scip_path(run_dir, RIPGREP_PIN)
    if not scip.is_file():
        subprocess.run(['cargo', 'fetch', '--locked'], cwd=clone, check=True)
        subprocess.run([*rust_analyzer(clone), 'scip', '.', '--output', str(scip)],
                       cwd=clone, check=True)
    return scip, hashlib.sha256(scip.read_bytes()).hexdigest()


def manifest(corpus: str, path: Path, scip=None) -> str:
    def q(value: str) -> str:
        """A TOML basic string. JSON's escaping is TOML's, once control characters,
        which JSON leaves raw (DEL) and TOML forbids, are refused."""
        if any(ord(c) < 0x20 or ord(c) == 0x7f for c in value):
            raise click.ClickException(f'{value!r} holds a control character')
        return json.dumps(value, ensure_ascii=False)
    lines = [f'name = {q(corpus)}', '', '[[source]]', 'kind = "local"',
             f'name = {q(corpus)}', f'path = {q(str(path))}']
    if scip:
        lines += [f'scip = {q(str(scip[0]))}', f'scip_sha256 = {q(scip[1])}']
    return '\n'.join(lines) + '\n'


def index(run_dir: Path, corpus: str) -> dict:
    """`codecite index <corpus>` from scratch, in the background; the output is kept for
    the index examples."""
    for suffix in ('', '-wal', '-shm'):
        Path(f'{corpus_db(run_dir, corpus)}{suffix}').unlink(missing_ok=True)
    logs = run_dir / 'index'
    logs.mkdir(parents=True, exist_ok=True)
    out, err = logs / f'{corpus}.out', logs / f'{corpus}.err'
    start = time.monotonic()
    with out.open('w') as stdout, err.open('w') as stderr:
        proc = subprocess.Popen([str(BINARY), 'index', corpus], cwd=run_dir,
                                env=env_for(run_dir), stdout=stdout, stderr=stderr)
        while True:
            try:
                proc.wait(timeout=30)
                break
            except subprocess.TimeoutExpired:
                click.echo(f'  indexing {corpus}: {time.monotonic() - start:.0f}s', err=True)
    seconds = round(time.monotonic() - start, 1)
    if proc.returncode != 0:
        raise click.ClickException(f'codecite index {corpus} failed; see {err}')
    return {'seconds': seconds}


def build_all(run_dir: Path, linux: Path) -> None:
    click.echo('building target/release/codecite', err=True)
    try:
        subprocess.run(['cargo', 'build', '--release', '--locked', '-p', 'codecite'],
                       cwd=REPO, check=True)
    except subprocess.CalledProcessError as err:
        raise click.ClickException(f'cargo build failed ({err.returncode})') from err
    check_linux(linux, LINUX_PIN)
    run_dir.mkdir(parents=True, exist_ok=True)
    prepare_ripgrep(run_dir)
    prepare_codecite(run_dir)
    prepare_shop(run_dir)
    scip = ripgrep_scip(run_dir)
    corpora = run_dir / 'corpora'
    corpora.mkdir(exist_ok=True)
    (corpora / 'linux.toml').write_text(
        manifest('linux', linux))
    (corpora / 'ripgrep.toml').write_text(
        manifest('ripgrep', run_dir / 'ripgrep', scip))
    (corpora / 'codecite.toml').write_text(
        manifest('codecite', run_dir / 'codecite'))
    timings = {}
    for corpus in ('shop', 'codecite', 'ripgrep', 'linux'):
        click.echo(f'indexing {corpus}', err=True)
        timings[corpus] = index(run_dir, corpus)
    (run_dir / 'build.json').write_text(
        json.dumps({'linux': str(linux), 'index': timings}, indent=2) + '\n')


# run.

def run_example(ex: Example, run_dir: Path, linux: Path, keycloak: Path,
                raw: dict[str, str]) -> tuple[str, str]:
    """The example's output as the docs show it, and its stdout unchanged."""
    argv = list(ex.argv)
    if ex.source:
        citation = first_citation(raw[ex.source.partition(':')[0]])
        argv = [citation if a == '{citation}' else a for a in argv]
    if ex.tool == 'codecite' and argv[0] == 'index':
        # Indexing is recorded by `build`, which indexes from scratch.
        stdout = (run_dir / 'index' / f'{ex.corpus}.out').read_text()
    else:
        if ex.tool == 'rg':
            cmd, cwd = [find_tool('rg'), *argv], linux if ex.corpus == 'linux' else run_dir / ex.corpus
        else:
            cmd = [str(BINARY), *argv]
            # `context` reads the file's imports, so the demo's commands run inside it.
            cwd = {'keycloak': keycloak, 'shop': run_dir / 'shop'}.get(ex.corpus, run_dir)
        # rg given no path reads an open stdin instead of the directory, so it gets none.
        done = subprocess.run(cmd, cwd=cwd, env=env_for(run_dir), stdin=subprocess.DEVNULL,
                              capture_output=True, text=True)
        if done.returncode != ex.exit:
            raise click.ClickException(f'{ex.name} failed ({done.returncode}): {done.stderr}')
        stdout = done.stdout
    text = shown(ex.tool, argv) + '\n' + cut(stdout.rstrip('\n'), ex.max_lines)
    return text, stdout


def measure(run_dir: Path, linux: Path) -> dict:
    build = json.loads((run_dir / 'build.json').read_text())
    db = corpus_db(run_dir, 'linux')
    conn = sqlite3.connect(f'file:{db}?mode=ro', uri=True)
    count = lambda table: conn.execute(f'SELECT count(*) FROM {table}').fetchone()[0]  # noqa: E731
    numbers = {
        'linux_files': count('document'),
        'linux_chunks': count('chunk'),
        'linux_definitions': count('symbol'),
        'linux_index_seconds': build['index']['linux']['seconds'],
        'linux_db_bytes': db.stat().st_size,
    }
    conn.close()
    # No search time here: the docs and the landing page take theirs from
    # experiments/search-speed (`uv run search-speed docs`).
    rg = subprocess.run([find_tool('rg'), '-n', 'vfs_read'], cwd=linux, env=env_for(run_dir),
                        stdin=subprocess.DEVNULL, capture_output=True, text=True, check=True)
    numbers['rg_vfs_read_lines'] = len(rg.stdout.splitlines())
    return numbers


def run_all(run_dir: Path, examples: list[Example], keycloak: Path) -> None:
    linux = Path(json.loads((run_dir / 'build.json').read_text())['linux'])
    check_linux(linux, LINUX_PIN)
    if any(ex.corpus == 'keycloak' for ex in examples):
        check_checkout(keycloak, KEYCLOAK_PIN, 'Keycloak')
    texts, raw = {}, {}
    for ex in examples:
        click.echo(f'running {ex.name}', err=True)
        text, raw[ex.name] = run_example(ex, run_dir, linux, keycloak, raw)
        texts[ex.name] = sanitise(text, run_dir, extra=[linux, keycloak])
    numbers = measure(run_dir, linux)
    # Every output is sanitised before any is written.
    OUTPUT.mkdir(exist_ok=True)
    for old in OUTPUT.glob('*.txt'):
        old.unlink()
    for name, text in texts.items():
        (OUTPUT / f'{name}.txt').write_text(text + '\n')
    (OUTPUT / 'numbers.json').write_text(json.dumps(numbers, indent=2, sort_keys=True) + '\n')
    SITE_JSON.parent.mkdir(parents=True, exist_ok=True)
    SITE_JSON.write_text(json.dumps(site_data(OUTPUT), indent=2, ensure_ascii=False) + '\n')


# CLI.

@click.group()
def cli() -> None:
    """Regenerate the docs' examples from real runs."""


run_dir_option = click.option('--run-dir', type=click.Path(path_type=Path), default=DEFAULT_RUN,
                              show_default=True, help='Private directory for clones and corpora.')


@cli.command()
@run_dir_option
@click.option('--linux', type=click.Path(path_type=Path), default=DEFAULT_LINUX,
              show_default=True, help=f'A clean Linux checkout at {LINUX_PIN[:12]}.')
def build(run_dir: Path, linux: Path) -> None:
    """Build the binary, clone ripgrep and codecite, make ripgrep's SCIP index and index
    every corpus from scratch."""
    build_all(run_dir.expanduser().resolve(), linux.expanduser().resolve())


@cli.command()
@run_dir_option
@click.option('--keycloak', type=click.Path(path_type=Path), default=DEFAULT_KEYCLOAK,
              show_default=True,
              help=f'A clean Keycloak checkout at {KEYCLOAK_PIN[:12]} with a CodeGraph index.')
def run(run_dir: Path, keycloak: Path) -> None:
    """Run every example in examples.toml and write output/ and the site's data."""
    run_all(run_dir.expanduser().resolve(), load_examples(EXAMPLES),
            keycloak.expanduser().resolve())


@cli.command()
@click.argument('docs', nargs=-1, type=click.Path(exists=True, path_type=Path))
def check(docs: tuple[Path, ...]) -> None:
    """Report every marked doc block that differs from its output."""
    problems = check_docs(list(docs) or default_docs(), OUTPUT) + check_site(SITE_JSON, OUTPUT)
    for problem in problems:
        click.echo(problem, err=True)
    if problems:
        sys.exit(1)
    click.echo('every example matches its output')


if __name__ == '__main__':
    cli()
