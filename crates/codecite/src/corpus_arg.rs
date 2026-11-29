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
/// indexing the current directory. `for_dir` gets the first word when it
/// was tried as a corpus and wasn't one, so its error can say so, and runs
/// only when no corpus was given.
pub(crate) fn split<T>(
    mut words: Vec<T>,
    kind: Words,
    name: impl Fn(&T) -> Option<&str>,
    known: impl Fn(&str) -> bool,
    for_dir: impl FnOnce(Option<&T>) -> anyhow::Result<String>,
) -> anyhow::Result<(String, Vec<T>)> {
    match (kind, words.len()) {
        (_, 0) => anyhow::bail!("give a query"),
        (_, 1) => Ok((for_dir(None)?, words)),
        (Words::One, 2) => {
            // Two positionals keep their old meaning without asking whether
            // the corpus exists: opening it reports a missing one.
            let corpus = name(&words[0])
                .ok_or_else(|| anyhow::anyhow!("the corpus name is not valid UTF-8"))?
                .to_owned();
            words.remove(0);
            Ok((corpus, words))
        }
        (Words::One, n) => anyhow::bail!("expected a corpus and one query word, got {n} words"),
        (Words::Join, _) => {
            if let Some(corpus) = name(&words[0]).filter(|n| known(n)).map(str::to_owned) {
                words.remove(0);
                return Ok((corpus, words));
            }
            let corpus = for_dir(Some(&words[0]))?;
            Ok((corpus, words))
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
        for_dir_answer(names, &cwd, command, tried.and_then(&name))
    })
}

/// The corpus indexing `dir` given the names of every corpus that does, or
/// the error saying why there isn't exactly one. `tried` is a first word
/// that was tried as a corpus and wasn't one.
fn for_dir_answer(
    mut names: Vec<String>,
    dir: &Path,
    command: &str,
    tried: Option<&str>,
) -> anyhow::Result<String> {
    let dir = dir.display();
    match names.len() {
        0 => {
            let prefix = tried.map_or(String::new(), |w| format!("`{w}` is not a corpus, and "));
            anyhow::bail!(
                "{prefix}no corpus indexes {dir}: run `codecite index` here to index this \
                 repository, or name a corpus (`codecite corpora` lists them)"
            )
        }
        1 => Ok(names.remove(0)),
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

    fn name(word: &String) -> Option<&str> {
        Some(word.as_str())
    }

    fn known(word: &str) -> bool {
        word == "app"
    }

    fn here(_: Option<&String>) -> anyhow::Result<String> {
        Ok("here".into())
    }

    fn never(_: Option<&String>) -> anyhow::Result<String> {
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
    fn the_tried_word_reaches_the_directory_lookup() {
        let err = split(s(&["nosuch", "foo"]), Words::Join, name, known, |tried| {
            anyhow::bail!("tried {tried:?}")
        })
        .unwrap_err();
        assert_eq!(err.to_string(), "tried Some(\"nosuch\")");
    }

    #[test]
    fn the_directory_lookup_error_propagates() {
        let err = split(s(&["foo"]), Words::One, name, known, |tried| {
            anyhow::bail!("tried {tried:?}")
        })
        .unwrap_err();
        assert_eq!(err.to_string(), "tried None");
    }

    #[test]
    fn three_words_are_too_many_for_one_word_commands() {
        let err = split(s(&["a", "b", "c"]), Words::One, name, known, never).unwrap_err();
        assert!(err.to_string().contains("got 3 words"), "{err}");
    }

    #[test]
    fn no_match_says_how_to_index() {
        let err = for_dir_answer(Vec::new(), Path::new("/w"), "search", None).unwrap_err();
        assert_eq!(
            err.to_string(),
            "no corpus indexes /w: run `codecite index` here to index this repository, \
             or name a corpus (`codecite corpora` lists them)"
        );
    }

    #[test]
    fn no_match_after_a_tried_word_names_it() {
        let err =
            for_dir_answer(Vec::new(), Path::new("/w"), "search", Some("nosuch")).unwrap_err();
        assert!(
            err.to_string().starts_with(
                "`nosuch` is not a corpus, and no corpus indexes /w: run `codecite index`"
            ),
            "{err}"
        );
    }

    #[test]
    fn several_matches_are_listed() {
        let err = for_dir_answer(s(&["a", "b"]), Path::new("/w"), "def", None).unwrap_err();
        assert_eq!(
            err.to_string(),
            "several corpora index /w: a, b; name one, as in `codecite def a ...`"
        );
    }

    #[test]
    fn one_match_is_the_corpus() {
        let corpus = for_dir_answer(s(&["a"]), Path::new("/w"), "def", Some("x")).unwrap();
        assert_eq!(corpus, "a");
    }
}
