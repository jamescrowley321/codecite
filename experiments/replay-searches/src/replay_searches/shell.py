"""Search intents in an agent's Bash commands: grep, rg, git grep and find.

A command is split at `;`, `&&`, `||`, `|` and `&`. A grep that reads a pipe
filters another command's output, so it is not a search of the tree and is
skipped. A `cd` moves the working directory for the rest of the command and
for the agent's later commands, as Claude Code's Bash tool keeps it. Paths are
made relative to the project root; a search wholly outside it is dropped.
"""

import posixpath
import shlex

ROOT = '/work/project'
SEPARATORS = {';', '&&', '||', '|', '&', ';;', '|&'}
# Options of grep, rg and git grep that take a value as the next word.
VALUED = {
    'grep': set('efmABCD') | {'--regexp', '--file', '--max-count', '--include', '--exclude',
                              '--exclude-dir', '--context', '--after-context',
                              '--before-context', '--label', '--color', '--colour'},
    'rg': set('efgtTmABCMjE') | {'--regexp', '--file', '--glob', '--iglob', '--type',
                                 '--type-not', '--max-count', '--context', '--after-context',
                                 '--before-context', '--max-columns', '--threads',
                                 '--encoding', '--max-depth', '--sort', '--sortr', '--color',
                                 '--colors', '--replace'},
}
VALUED['git'] = VALUED['grep'] | {'--max-depth', '--threads'}
SHORT_VALUED = {
    'grep': set('efmABCD'),
    'rg': set('efgtTmABCMjEr'),
    'git': set('efmABC'),
}


def relative(path, cwd):
    """`path` as the agent named it, from `cwd` (relative to the root), made
    relative to the project root: '' for the root, None outside it."""
    if path.startswith('/'):
        full = posixpath.normpath(path)
    else:
        full = posixpath.normpath(posixpath.join(ROOT, cwd, path))
    if full == ROOT:
        return ''
    if full.startswith(ROOT + '/'):
        return full[len(ROOT) + 1:]
    return None


def ere(bre):
    """A GNU basic regular expression as an extended one, the dialect rg reads:
    `\\|`, `\\(`, `\\)`, `\\{`, `\\}`, `\\+` and `\\?` lose their backslash, and the
    bare characters gain one."""
    out, i = [], 0
    special = '|(){}+?'
    while i < len(bre):
        c = bre[i]
        if c == '\\' and i + 1 < len(bre):
            nxt = bre[i + 1]
            out.append(nxt if nxt in special else c + nxt)
            i += 2
            continue
        out.append('\\' + c if c in special else c)
        i += 1
    return ''.join(out)


def split(command):
    """The command's simple commands, each as (words, reads_a_pipe), or None
    when it can't be split (unbalanced quotes, a here-document)."""
    if '<<' in command:
        return None
    lexer = shlex.shlex(command.replace('\n', ' ; '), posix=True, punctuation_chars=';&|()<>')
    lexer.whitespace_split = True
    try:
        tokens = list(lexer)
    except ValueError:
        return None
    commands, words, piped, skip = [], [], False, False
    for token in tokens:
        if skip:
            skip = False
            continue
        if token in SEPARATORS or token in {'(', ')'}:
            if words:
                commands.append((words, piped))
            words, piped = [], token in {'|', '|&'}
            continue
        if set(token) <= set('<>&'):
            # A redirection: drop its target, and a file descriptor before it.
            if words and words[-1].isdigit():
                words.pop()
            # Every redirection names a target (`>&2`, `2>&1`, `&>f`), never a path.
            skip = True
            continue
        words.append(token)
    if words:
        commands.append((words, piped))
    return commands


def strip_env(words):
    while words and '=' in words[0] and not words[0].startswith(('-', '=')):
        words = words[1:]
    return words


def grep_intent(program, args, cwd, piped=False):
    """The search a grep, rg or git grep call makes, or None. One that reads a
    pipe (`piped`) and names no file filters text, so it makes none."""
    flavour = {'grep': 'bre', 'egrep': 'ere', 'fgrep': 'bre', 'rg': 'rust', 'git': 'bre'}[program]
    family = {'egrep': 'grep', 'fgrep': 'grep'}.get(program, program)
    fixed = program == 'fgrep'
    ignore_case = word = recursive = False
    patterns, globs, types, positional = [], [], [], []
    i, ended = 0, False
    while i < len(args):
        arg = args[i]
        i += 1
        if ended or not arg.startswith('-') or arg == '-':
            positional.append(arg)
            continue
        if arg == '--':
            ended = True
            continue
        if arg.startswith('--'):
            name, eq, value = arg.partition('=')
            if name in VALUED[family] and not eq:
                if i >= len(args):
                    return None
                value = args[i]
                i += 1
            if name == '--regexp':
                patterns.append(value)
            elif name in {'--include', '--glob', '--iglob'}:
                globs.append(value)
            elif name == '--type':
                types.append(value)
            elif name == '--ignore-case':
                ignore_case = True
            elif name == '--word-regexp':
                word = True
            elif name == '--fixed-strings':
                fixed = True
            elif name == '--extended-regexp':
                flavour = 'ere'
            elif name == '--perl-regexp':
                flavour = 'pcre'
            elif name == '--recursive':
                recursive = True
            continue
        # A cluster of short flags; one that takes a value ends it.
        j = 1
        while j < len(arg):
            flag = arg[j]
            j += 1
            if flag in SHORT_VALUED[family]:
                value = arg[j:]
                if not value:
                    if i >= len(args):
                        return None
                    value = args[i]
                    i += 1
                if flag == 'e':
                    patterns.append(value)
                elif flag == 'g' and family == 'rg':
                    globs.append(value)
                elif flag == 't' and family == 'rg':
                    types.append(value)
                break
            if flag == 'i':
                ignore_case = True
            elif flag == 'w':
                word = True
            elif flag == 'F':
                fixed = True
            elif flag == 'E' and family != 'rg':
                flavour = 'ere'
            elif flag == 'P':
                flavour = 'pcre'
            elif flag in 'rR':
                recursive = True
    if not patterns:
        if not positional:
            return None
        patterns.append(positional.pop(0))
    if len(patterns) != 1 or not patterns[0]:
        return None
    if not positional:
        if piped or (family == 'grep' and not recursive):
            return None
        positional = ['.']
    paths = [relative(p, cwd) for p in positional]
    paths = [p for p in paths if p is not None]
    if not paths:
        return None
    # rg and git grep always recurse; grep only with -r, else it skips directories.
    return dict(kind='bash-grep', pattern=patterns[0], paths=paths, ignore_case=ignore_case,
                word=word, fixed=fixed, flavour=flavour, globs=globs, types=types,
                recursive=recursive or family != 'grep')


def find_intent(args, cwd):
    """The file-name search a find call makes, or None."""
    roots, i = [], 0
    while i < len(args) and not args[i].startswith(('-', '(', '!')):
        roots.append(args[i])
        i += 1
    pattern = ignore_case = None
    while i < len(args):
        if args[i] in {'-name', '-iname'} and i + 1 < len(args):
            if pattern is not None:
                return None
            pattern, ignore_case = args[i + 1], args[i] == '-iname'
            i += 2
            continue
        i += 1
    if pattern is None:
        return None
    paths = [relative(p, cwd) for p in roots or ['.']]
    paths = [p for p in paths if p is not None]
    if not paths:
        return None
    return dict(kind='bash-find', pattern=pattern, paths=paths, ignore_case=ignore_case)


def searches(command, cwd):
    """The searches one Bash command makes, and the working directory (relative to
    the root) it leaves."""
    commands = split(command)
    if commands is None:
        return [], cwd
    found = []
    for words, piped in commands:
        words = strip_env(words)
        if not words:
            continue
        program = posixpath.basename(words[0])
        if program == 'cd':
            target = relative(words[1], cwd) if len(words) > 1 else ''
            if target is not None:
                cwd = target
            continue
        if program == 'git' and len(words) > 1 and words[1] == 'grep':
            intent = grep_intent('git', words[2:], cwd, piped)
        elif program in {'grep', 'egrep', 'fgrep', 'rg'}:
            intent = grep_intent(program, words[1:], cwd, piped)
        elif program == 'find':
            intent = find_intent(words[1:], cwd)
        else:
            continue
        if intent is not None:
            found.append(intent)
    return found, cwd
