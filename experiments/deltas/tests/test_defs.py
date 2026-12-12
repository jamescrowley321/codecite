import pytest

from deltas import defs


@pytest.mark.parametrize('path, line, want', [
    ('a.py', 'def load_config(path):', ['load_config']),
    ('a.py', '    async def fetch_token(self):', ['fetch_token']),
    ('a.py', 'class TokenCache(Base):', ['TokenCache']),
    ('a.py', 'load_config(path)', []),
    ('a.go', 'func NewClient(opts Options) *Client {', ['NewClient']),
    ('a.go', 'func (c *Client) Do(req *Request) error {', ['Do']),
    ('a.go', 'type Client struct {', ['Client']),
    ('a.rs', 'pub(crate) async fn open_corpus(path: &Path) -> Result<()> {', ['open_corpus']),
    ('a.rs', 'struct Chunk {', ['Chunk']),
    ('a.rs', 'let chunk = open_corpus(path);', []),
    ('A.java', 'public final class RealmManager {', ['RealmManager']),
    ('A.java', '    public static List<String> realmNames(Session s) {', ['realmNames']),
    ('A.java', '        return realmNames(session);', []),
    ('A.java', '        foo.bar(baz);', []),
    ('a.ts', 'export function buildOidcConfig(env: OidcEnv) {', ['buildOidcConfig']),
    ('a.ts', 'export const parseScope = (s: string) => s.split(" ");', ['parseScope']),
    ('a.ts', 'const limit = 10;', []),
    ('a.md', 'def load_config(path):', []),
])
def test_names(path, line, want):
    assert defs.names(path, line) == want


def test_defined_in_keeps_order_without_repeats():
    text = 'class A:\n    def run(self):\n        pass\n\ndef run():\n    pass\n'
    assert defs.defined_in('m.py', text) == ['A', 'run']


def test_words():
    assert defs.words('x = load_config($path) + a.b') == {'x', 'load_config', '$path', 'a', 'b'}
