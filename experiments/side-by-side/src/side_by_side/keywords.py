"""The keywords a grep-like tool gets for a question, by one fixed rule.

`rg`, `git grep` and zoekt can't take a plain-English question, so each question is turned,
once, into the words an agent would most likely grep for. The rule is mechanical so that it
can be read, rerun and argued with; its output is committed as keywords.json.

1. A question that is one symbol (`vfs_read`, `Flag.name_long`) gives its parts, split at `.`
   and `::`, matched as case-sensitive whole words. A one-word question labelled a term, not a
   name (`preadv2`), follows rule 2.
2. Otherwise, up to three keywords, matched case-insensitively as substrings:
   a. code-like tokens first, in the order they appear: anything in backticks, and any word
      with `_`, an inner capital, `::`, a dot between letters, a `/` or a leading `--`. A path
      gives its last part, a qualified name (`a.b`, `a::b`) its last part unless it is a file
      name (`walk.rs`), and `--flag` loses its dashes;
   b. then the remaining words of at least four letters that are not stop words, longest
      first (ties in the order they appear), each with a plural or `-ing`/`-ed` ending cut
      off, so `lenses` greps as `lens` and `binaries` as `binar`.
   A conventional-commit prefix (`feat(scope):`) drops its type and keeps its scope as a word.
"""

import re

LIMIT = 3

STOP = frozenset('''
a about above after again against all also an and any are as at be because been before being
below between both but by can could did do does doing done down during each else even every
few for from further get gets got had has have having here how however if in into is it its
just least less like made make makes many may more most much must need needs new no nor not
now of off on once one only or other our out over own per same should since so some such than
that the their them then there these they this those through to too under until up upon use
used uses using very via was way we were what when where whether which while who whom whose
why will with within without would yet you your
add adds added fix fixes fixed feat chore docs test tests refactor perf build style revert
ci bump drop drops make let lets keep keeps still instead already rather into onto back
does done thing things something anything nothing part kind sure first last next
another other others outside inside tell tells told check checks work works happen happens
always never really actually whole given give goes going come comes ensure though says said
where which there they them stay stays turn turns right wrong instead around
'''.split())

CONVENTIONAL = re.compile(r'^\s*(?P<type>[a-z]+)(?:\((?P<scope>[^)]*)\))?!?:\s*')
BACKTICK = re.compile(r'`([^`\n]+)`')
TOKEN = re.compile(r'[A-Za-z0-9_][A-Za-z0-9_./:\-]*[A-Za-z0-9_]|[A-Za-z0-9_]')
SINGLE = re.compile(r'^[A-Za-z_][A-Za-z0-9_]*(?:(?:\.|::)[A-Za-z_][A-Za-z0-9_]*)*$')


def symbol_parts(text):
    """A one-token question's parts: `Flag.name_long` -> ['Flag', 'name_long']."""
    return [p for p in re.split(r'\.|::', text.strip()) if p]


def is_symbol(text):
    return bool(SINGLE.match(text.strip()))


def code_like(token):
    return ('_' in token or '::' in token or '/' in token or token.startswith('--')
            or re.search(r'[a-z][A-Z]', token) is not None
            or re.search(r'[A-Za-z]\.[A-Za-z]', token) is not None)


FILE = re.compile(r'\.(md|rs|py|go|ts|tsx|js|jsx|mjs|tf|toml|json|ya?ml|sh|java|c|h|txt|lock)$')


def shorten(token):
    """The part of a code-like token an agent would grep for: a path's last part, a qualified
    name's last part, a flag without its dashes; a file name stays whole."""
    token = token.strip('.,;:()[]{}"\'<>!?').lstrip('-')
    if '/' in token.strip('/'):
        token = [p for p in token.split('/') if p][-1]
    if '::' in token:
        token = token.split('::')[-1]
    if '.' in token and not FILE.search(token):
        token = [p for p in token.split('.') if p][-1]
    return token


def stem(word):
    w = word.lower()
    if len(w) > 5 and w.endswith(('ies', 'ied')):
        return w[:-3]
    if len(w) > 4 and w.endswith('sses'):
        return w[:-2]
    if len(w) > 4 and re.search(r'(s|x|ch|sh)es$', w):
        return w[:-2]
    if len(w) > 6 and w.endswith('ing'):
        return w[:-3]
    if len(w) > 5 and w.endswith('ed'):
        return w[:-2]
    if len(w) > 4 and w.endswith('s') and not w.endswith(('ss', 'us', 'is')):
        return w[:-1]
    return w


def extract(text, symbol=None, limit=LIMIT):
    """(keywords, symbol): the keywords for `text`, and the symbol when the question is one.
    `symbol` None decides by the text (one token is a symbol); False forces rule 2, for a
    one-word question that is a term, not a name (`preadv2`)."""
    text = text.strip()
    if symbol is None:
        symbol = is_symbol(text)
    if symbol:
        return symbol_parts(text), text
    picked = []

    def take(word):
        if word and word.lower() not in (p.lower() for p in picked) and len(picked) < limit:
            picked.append(word)

    m = CONVENTIONAL.match(text)
    scope = None
    if m:
        scope = m['scope']
        text = text[m.end():]
    # a. Code-like tokens, in order of appearance: backticked spans first claim their text.
    spans = []
    for b in BACKTICK.finditer(text):
        spans.append((b.start(), b[1]))
    # Each span blanked to as many spaces, so `rest`'s offsets are `text`'s and the two
    # kinds of token sort by where they appear.
    rest = BACKTICK.sub(lambda b: ' ' * len(b[0]), text)
    for t in TOKEN.finditer(rest):
        if code_like(t[0]):
            spans.append((t.start() + 0.5, t[0]))
    for _pos, token in sorted(spans):
        inner = TOKEN.findall(token)
        best = max(inner, key=len) if inner else ''
        if len(inner) > 1 and not code_like(token.strip()):
            best = next((i for i in inner if code_like(i)), best)
        word = shorten(best)
        if len(word) >= 3 and word.lower() not in STOP:
            take(word)
    # b. Content words, longest first.
    words = []
    if scope:
        words += [w for w in re.split(r'[^A-Za-z0-9]+', scope) if w]
    prose = TOKEN.sub(lambda t: ' ' if code_like(t[0]) else t[0], rest)
    words += re.findall(r'[A-Za-z][A-Za-z0-9\-]*', prose)
    seen, ordered = set(), []
    for i, w in enumerate(words):
        for part in w.split('-'):
            s = stem(part)
            if len(part) >= 4 and part.lower() not in STOP and s not in seen:
                seen.add(s)
                ordered.append((-len(part), i, s))
    for _neg, _i, s in sorted(ordered):
        # One of two forms of a word (`binar` and `binary`): the shorter already matches both.
        if not any(s.startswith(p.lower()) or p.lower().startswith(s) for p in picked):
            take(s)
    return picked, None
