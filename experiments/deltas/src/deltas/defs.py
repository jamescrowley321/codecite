"""Which names a line of source defines, by per-language patterns.

One rule serves both directions: `names(path, line)` lists what a line defines, and a file
defines a symbol when one of its lines lists it. Labels come from these patterns and `git grep`
alone, so no tool the benchmark times decides what is right. The patterns are deliberately
plain (a declaration keyword, or a method signature's shape); a name they miss is a question
not asked, never a wrong label, because every label is checked against the whole tree.
"""

import re
from pathlib import Path

# File extension -> language.
LANGUAGES = {
    '.go': 'go', '.py': 'python', '.pyi': 'python', '.rs': 'rust', '.java': 'java',
    '.kt': 'java', '.ts': 'ts', '.tsx': 'ts', '.js': 'ts', '.jsx': 'ts', '.mjs': 'ts',
    '.cjs': 'ts', '.mts': 'ts', '.cts': 'ts',
}
NAME = r'(?P<name>[A-Za-z_$][\w$]*)'
JAVA_MODIFIERS = r'(?:(?:public|protected|private|static|final|abstract|default|synchronized|' \
    r'native|override|open|suspend|internal)\s+)*'
TS_MODIFIERS = r'(?:(?:export|default|declare|async|public|private|protected|static|readonly|' \
    r'abstract|override)\s+)*'
PATTERNS = {
    'python': [rf'^\s*(?:async\s+)?def\s+{NAME}\s*\(', rf'^\s*class\s+{NAME}\b'],
    'go': [rf'^func\s+(?:\([^)]*\)\s*)?{NAME}\s*[\[(]', rf'^\s*type\s+{NAME}\b'],
    'rust': [rf'^\s*(?:pub(?:\([^)]*\))?\s+)?(?:(?:const|async|unsafe|extern\s+"C")\s+)*'
             rf'(?:fn|struct|enum|trait|type|mod|union)\s+{NAME}\b',
             rf'^\s*macro_rules!\s*{NAME}\b'],
    'java': [rf'^\s*{JAVA_MODIFIERS}(?:class|interface|enum|record|@interface|object)\s+{NAME}\b',
             rf'^\s*{JAVA_MODIFIERS}(?:<[^>]+>\s+)?[\w.$]+(?:<[^;=()]*>)?(?:\[\])*\s+{NAME}\s*'
             r'\([^;]*$',
             rf'^\s*{JAVA_MODIFIERS}fun\s+(?:<[^>]+>\s+)?(?:[\w.]+\.)?{NAME}\s*\('],
    'ts': [rf'^\s*{TS_MODIFIERS}(?:function\*?|class|interface|type|enum)\s+{NAME}\b',
           rf'^\s*{TS_MODIFIERS}(?:const|let|var)\s+{NAME}\s*=\s*(?:async\s*)?'
           r'(?:function\b|\([^)]*\)\s*(?::[^=]+)?=>|[\w$]+\s*=>)'],
}
COMPILED = {lang: [re.compile(p) for p in ps] for lang, ps in PATTERNS.items()}
# Words a signature-shaped Java line can start with that are not a return type.
NOT_TYPES = {'return', 'new', 'throw', 'else', 'case', 'if', 'for', 'while', 'switch', 'catch',
             'synchronized', 'try', 'do'}
WORD = re.compile(r'[A-Za-z_$][\w$]*')


def language(path):
    return LANGUAGES.get(Path(path).suffix.lower())


def names(path, line):
    """The names `line` of `path` defines, in order, without repeats."""
    lang = language(path)
    if lang is None:
        return []
    found = []
    for pattern in COMPILED[lang]:
        m = pattern.search(line)
        if not m:
            continue
        name = m['name']
        if lang == 'java' and line.split()[:1] and line.split()[0] in NOT_TYPES:
            continue
        if name not in found and name not in NOT_TYPES:
            found.append(name)
    return found


def defined_in(path, text):
    """Every name the file's text defines."""
    out = []
    for line in text.splitlines():
        for name in names(path, line):
            if name not in out:
                out.append(name)
    return out


def words(line):
    return set(WORD.findall(line))
