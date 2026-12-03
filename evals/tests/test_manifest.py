"""The corpus manifest the harness stages for a size-dial task."""

import tomllib

from codecite_evals import config
from codecite_evals.manifest import with_spec_adapter


def sources(text):
    return tomllib.loads(text)["source"]


def test_a_manifest_from_before_the_adapter_key_offers_its_documents_to_the_spec_reader():
    for size in ("m", "l"):
        text = (config.task_dir("house-rules") / "corpus" / f"{size}.toml").read_text()
        before, after = sources(text), sources(with_spec_adapter(text))
        documents = [s for s in before if s["kind"] == "document"]
        assert documents and all("adapter" not in s for s in documents)
        # Every document gains the key, and nothing else changes.
        assert after == [{**s, "adapter": "spec"} if s["kind"] == "document" else s for s in before]


def test_a_manifest_without_documents_is_unchanged():
    text = (config.task_dir("house-rules") / "corpus" / "s.toml").read_text()
    assert with_spec_adapter(text) == text


def test_a_manifest_that_names_an_adapter_is_taken_as_written():
    text = """name = "eval"

[[source]]
kind = "document"
name = "rfc6749"
url = "https://www.rfc-editor.org/rfc/rfc6749.html"
sha256 = "00"
adapter = "spec"

[[source]]
kind = "document"
name = "notes"
url = "https://example.org/notes.html"
sha256 = "11"
"""
    assert with_spec_adapter(text) == text


def test_prepare_stages_the_size_dial_manifest_through_it():
    prepare = (config.EVALS_DIR / "inspect" / "prepare.sh").read_text()
    assert "manifest_text = with_spec_adapter(manifest_text)" in prepare
