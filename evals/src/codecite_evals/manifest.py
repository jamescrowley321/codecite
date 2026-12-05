"""The corpus manifest the harness stages for a size-dial task.

Standard library only: `inspect/prepare.sh` imports it with the host's own
Python, outside the eval's environment.
"""

import re
import tomllib

# A [[source]] table's `kind = "document"` line, which the key goes after.
_DOCUMENT_KIND = re.compile(r'(?m)^kind\s*=\s*"document"[ \t]*(#.*)?$')


def with_spec_adapter(text: str) -> str:
    """`text`, a corpus manifest, with `adapter = "spec"` on every document
    source when no source names an adapter.

    A manifest that names no adapter was written before codecite had the key
    (#191), when every document was offered to the spec reader and split as a
    generic document only when the reader found no spec layout. Since #191 a
    document is read as a spec only with `adapter = "spec"`, which still falls
    back to the generic split, so the key keeps such a manifest's corpus as it
    was. A frozen task's manifest can't gain it, so the harness supplies it
    when it stages the corpus. A manifest that names an adapter on any source
    was written for the key and is taken as written.
    """
    sources = tomllib.loads(text).get("source", [])
    if any("adapter" in s for s in sources) or not any(s.get("kind") == "document" for s in sources):
        return text
    blocks = re.split(r"(?m)^(?=\[\[source\]\])", text)
    out = []
    for block in blocks:
        if block.startswith("[[source]]") and tomllib.loads(block)["source"][0].get("kind") == "document":
            block, n = _DOCUMENT_KIND.subn(lambda m: m.group(0) + '\nadapter = "spec"', block, count=1)
            if n != 1:
                raise ValueError(f"no kind = \"document\" line to put the adapter after in:\n{block}")
        out.append(block)
    result = "".join(out)
    expected = [{**s, "adapter": "spec"} if s.get("kind") == "document" else s for s in sources]
    if tomllib.loads(result).get("source") != expected:
        raise ValueError("adding adapter = \"spec\" changed more than the document sources' adapter")
    return result


# A source's `use` or `license` line, which only the opt-in policy reads.
_LICENSE_KEY = re.compile(r'(?m)^[ \t]*(use|license)[ \t]*=[^\n]*\n?')


def without_license_keys(text: str) -> str:
    """`text`, a corpus manifest, without its sources' `use` and `license`.

    Since #396 codecite refuses a source that sets either key unless the
    manifest opts in with `[policy] license = true`. The frozen manifests
    (the size-dial tasks' and the history benchmark's) were written before
    that and can't change, so the harness drops the keys when it stages
    them. Neither key changes what is indexed for these manifests: none
    excludes a source.
    """
    sources = tomllib.loads(text).get("source", [])
    if not any("use" in s or "license" in s for s in sources):
        return text
    if any(s.get("use") == "excluded" for s in sources):
        raise ValueError("a source is excluded; dropping its `use` would index it")
    blocks = re.split(r"(?m)^(?=\[\[source\]\])", text)
    result = "".join(_LICENSE_KEY.sub("", b) if b.startswith("[[source]]") else b for b in blocks)
    before = tomllib.loads(text)
    strip = lambda s: {k: v for k, v in s.items() if k not in ("use", "license")}
    if tomllib.loads(result) != {**before, "source": [strip(s) for s in sources]}:
        raise ValueError("dropping `use` and `license` changed more than those keys")
    return result
