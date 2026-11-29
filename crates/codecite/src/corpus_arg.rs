//! Turns a query command's positionals into a corpus and a query, taking the
//! corpus from the current directory when the command names none (#337).

use std::path::Path;

use codecite_core::is_corpus_name;

use crate::project_dirs;

/// How a command reads its positionals after the corpus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Words {
    /// Any number of words, joined into one query (`search`, `grep`). When
    /// the first of two or more is not a known corpus, every word is the
    /// query.
    Join,
    /// One word: the query alone, or a corpus and then the query, exactly
    /// as before (`def`, `read`, `refs`, `graph`, `context`).
    One,
}

/// Splits `words` into a corpus name and the query words.
///
/// `name` gives a word's text when it could name a corpus, `known` says
/// whether a corpus by that name exists, and `for_dir` finds the corpus
/// indexing the current directory. `for_dir` runs only when no known
/// corpus was given, and hears whether a first word was tried as one; it
/// may then answer `None` (no corpus indexes the directory), and the tried
/// word is the corpus after all, as it was before #337, so opening it
/// reports the corpora that do exist.
pub(crate) fn split<T>(
    mut words: Vec<T>,
    kind: Words,
    name: impl Fn(&T) -> Option<&str>,
    known: impl Fn(&str) -> bool,
    for_dir: impl FnOnce(bool) -> anyhow::Result<Option<String>>,
) -> anyhow::Result<(String, Vec<T>)> {
    let first_is_corpus = |mut words: Vec<T>| {
        let corpus = name(&words[0])
            .ok_or_else(|| anyhow::anyhow!("the corpus name is not valid UTF-8"))?
            .to_owned();
        words.remove(0);
        Ok((corpus, words))
    };
    match (kind, words.len()) {
        (_, 0) => anyhow::bail!("give a query"),
        (_, 1) => match for_dir(false)? {
            Some(corpus) => Ok((corpus, words)),
            None => anyhow::bail!("no corpus indexes the current directory"),
        },
        // Two positionals keep their old meaning without asking whether the
        // corpus exists: opening it reports a missing one.
        (Words::One, 2) => first_is_corpus(words),
        (Words::One, n) => anyhow::bail!("expected a corpus and one query word, got {n} words"),
        (Words::Join, _) => {
            if let Some(corpus) = name(&words[0]).filter(|n| known(n)).map(str::to_owned) {
                words.remove(0);
                return Ok((corpus, words));
            }
            match for_dir(true)? {
                Some(corpus) => Ok((corpus, words)),
                None => first_is_corpus(words),
            }
        }
    }
}

/// Resolves a query command's positionals against the user's data
/// directory and the current directory. `command` names the command in
/// error messages, and `name` gives a word's text when it is UTF-8.
pub(crate) fn resolve<T>(
    command: &str,
    words: Vec<T>,
    kind: Words,
    name: impl Fn(&T) -> Option<&str>,
) -> anyhow::Result<(String, Vec<T>)> {
    let dirs = project_dirs()?;
    let data_dir = dirs.data_dir();
    // A known corpus is a valid name whose file exists; opening it is left
    // to the command, so a broken corpus still fails with its own error.
    let known = |word: &str| is_corpus_name(word) && data_dir.join(format!("{word}.db")).is_file();
    split(words, kind, &name, known, |tried| {
        let cwd = std::env::current_dir()
            .map_err(|e| anyhow::anyhow!("reading the current directory: {e}"))?;
        let found = codecite_core::corpora_for(data_dir, &cwd, None)?;
        let names = found.corpora.into_iter().map(|c| c.corpus).collect();
        for_dir_answer(names, &cwd, command, tried)
    })
}

/// [`resolve`] for `search` and `grep`: the corpus and the words joined
/// with spaces into one query.
pub(crate) fn joined(command: &str, words: Vec<String>) -> anyhow::Result<(String, String)> {
    let (corpus, words) = resolve(command, words, Words::Join, |w| Some(w.as_str()))?;
    Ok((corpus, words.join(" ")))
}

/// [`resolve`] for a command that takes one query word.
pub(crate) fn one(command: &str, words: Vec<String>) -> anyhow::Result<(String, String)> {
    let (corpus, mut words) = resolve(command, words, Words::One, |w| Some(w.as_str()))?;
    Ok((corpus, words.remove(0)))
}

/// [`resolve`] for `context`, whose query is a path that need not be UTF-8.
pub(crate) fn path(
    command: &str,
    words: Vec<std::path::PathBuf>,
) -> anyhow::Result<(String, std::path::PathBuf)> {
    let (corpus, mut words) = resolve(command, words, Words::One, |w| w.to_str())?;
    Ok((corpus, words.remove(0)))
}

/// The corpus indexing `dir` given the names of every corpus that does, or
/// the error saying why there isn't exactly one. With none, `tried` (a
/// first word was tried as a corpus) makes the answer `None` rather than
/// an error, so that word is opened as the corpus.
fn for_dir_answer(
    mut names: Vec<String>,
    dir: &Path,
    command: &str,
    tried: bool,
) -> anyhow::Result<Option<String>> {
    let dir = dir.display();
    match names.len() {
        0 if tried => Ok(None),
        0 => {
            anyhow::bail!(
                "no corpus indexes {dir}: run `codecite index` here to index this \
                 repository, or name a corpus (`codecite corpora` lists them)"
            )
        }
        1 => Ok(Some(names.remove(0))),
        _ => anyhow::bail!(
            "several corpora index {dir}: {}; name one, as in `codecite {command} {} ...`",
            names.join(", "),
            names[0]
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[expect(
        clippy::ptr_arg,
        reason = "split hands the closure &T, and T is String here"
    )]
    fn name(word: &String) -> Option<&str> {
        Some(word.as_str())
    }

    fn known(word: &str) -> bool {
        word == "app"
    }

    fn here(_: bool) -> anyhow::Result<Option<String>> {
        Ok(Some("here".into()))
    }

    fn never(_: bool) -> anyhow::Result<Option<String>> {
        panic!("the directory lookup ran although a corpus was given")
    }

    #[test]
    fn one_word_takes_the_directory_corpus() {
        for kind in [Words::Join, Words::One] {
            let (corpus, words) = split(s(&["retry backoff"]), kind, name, known, here).unwrap();
            assert_eq!(corpus, "here");
            assert_eq!(words, s(&["retry backoff"]));
        }
    }

    #[test]
    fn a_known_first_word_is_the_corpus() {
        let (corpus, words) = split(
            s(&["app", "retry backoff"]),
            Words::Join,
            name,
            known,
            never,
        )
        .unwrap();
        assert_eq!(corpus, "app");
        assert_eq!(words, s(&["retry backoff"]));
    }

    #[test]
    fn an_unknown_first_word_joins_the_query() {
        let (corpus, words) =
            split(s(&["retry", "backoff"]), Words::Join, name, known, here).unwrap();
        assert_eq!(corpus, "here");
        assert_eq!(words, s(&["retry", "backoff"]));
    }

    #[test]
    fn a_known_corpus_then_several_words() {
        let (corpus, words) = split(
            s(&["app", "retry", "backoff"]),
            Words::Join,
            name,
            known,
            never,
        )
        .unwrap();
        assert_eq!(corpus, "app");
        assert_eq!(words, s(&["retry", "backoff"]));
    }

    #[test]
    fn two_words_keep_their_meaning_without_a_lookup() {
        let unknown = |_: &str| -> bool { panic!("asked whether the corpus is known") };
        let (corpus, words) = split(
            s(&["nosuch", "Client.connect"]),
            Words::One,
            name,
            unknown,
            never,
        )
        .unwrap();
        assert_eq!(corpus, "nosuch");
        assert_eq!(words, s(&["Client.connect"]));
    }

    #[test]
    fn the_directory_lookup_hears_a_word_was_tried() {
        let err = split(s(&["nosuch", "foo"]), Words::Join, name, known, |tried| {
            anyhow::bail!("tried {tried}")
        })
        .unwrap_err();
        assert_eq!(err.to_string(), "tried true");
    }

    #[test]
    fn outside_every_corpus_the_tried_word_is_the_corpus() {
        // As before #337, so opening it names the corpora that do exist.
        let (corpus, words) = split(s(&["dmeo", "validate"]), Words::Join, name, known, |_| {
            Ok(None)
        })
        .unwrap();
        assert_eq!(corpus, "dmeo");
        assert_eq!(words, s(&["validate"]));
    }

    #[test]
    fn the_directory_lookup_error_propagates() {
        let err = split(s(&["foo"]), Words::One, name, known, |tried| {
            anyhow::bail!("tried {tried}")
        })
        .unwrap_err();
        assert_eq!(err.to_string(), "tried false");
    }

    #[test]
    fn three_words_are_too_many_for_one_word_commands() {
        let err = split(s(&["a", "b", "c"]), Words::One, name, known, never).unwrap_err();
        assert!(err.to_string().contains("got 3 words"), "{err}");
    }

    #[test]
    fn no_match_says_how_to_index() {
        let err = for_dir_answer(Vec::new(), Path::new("/w"), "search", false).unwrap_err();
        assert_eq!(
            err.to_string(),
            "no corpus indexes /w: run `codecite index` here to index this repository, \
             or name a corpus (`codecite corpora` lists them)"
        );
    }

    #[test]
    fn no_match_after_a_tried_word_leaves_it_the_corpus() {
        let found = for_dir_answer(Vec::new(), Path::new("/w"), "search", true).unwrap();
        assert_eq!(found, None);
    }

    #[test]
    fn several_matches_are_listed() {
        let err = for_dir_answer(s(&["a", "b"]), Path::new("/w"), "def", false).unwrap_err();
        assert_eq!(
            err.to_string(),
            "several corpora index /w: a, b; name one, as in `codecite def a ...`"
        );
    }

    #[test]
    fn one_match_is_the_corpus() {
        for tried in [false, true] {
            let corpus = for_dir_answer(s(&["a"]), Path::new("/w"), "def", tried).unwrap();
            assert_eq!(corpus.as_deref(), Some("a"));
        }
    }
}
