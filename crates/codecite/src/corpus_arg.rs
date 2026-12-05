//! Turns a query command's positionals into a corpus and a query, taking the
//! corpus from the current directory when the command names none (#337).

use std::path::Path;

use codecite_core::is_corpus_name;

use crate::{escape_controls, project_dirs};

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

/// A command's positionals, split.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Split<T> {
    /// The corpus to query.
    pub(crate) corpus: String,
    /// The query words.
    pub(crate) words: Vec<T>,
    /// A first word that could name a corpus but names none, so it was
    /// taken as part of the query in the directory's corpus. Worth a note:
    /// it may be a misspelt corpus, or one not indexed yet.
    pub(crate) joined: Option<String>,
}

/// Splits `words` into a corpus name and the query words.
///
/// `name` gives a word's text when it could name a corpus, `known` says
/// whether a corpus by that name exists, and `for_dir` finds the corpus
/// indexing the current directory, or says why there isn't one. `for_dir`
/// runs only when no known corpus was given, and hears the first word that
/// was tried as one, if any, so its error can say that word is no corpus
/// either.
pub(crate) fn split<T>(
    mut words: Vec<T>,
    kind: Words,
    name: impl Fn(&T) -> Option<&str>,
    known: impl Fn(&str) -> bool,
    for_dir: impl FnOnce(Option<&str>) -> anyhow::Result<String>,
) -> anyhow::Result<Split<T>> {
    match (kind, words.len()) {
        (_, 0) => anyhow::bail!("give a query"),
        (_, 1) => Ok(Split {
            corpus: for_dir(None)?,
            words,
            joined: None,
        }),
        // Two positionals keep their old meaning without asking whether the
        // corpus exists: opening it reports a missing one.
        (Words::One, 2) => {
            let corpus = name(&words[0])
                .ok_or_else(|| anyhow::anyhow!("the corpus name is not valid UTF-8"))?
                .to_owned();
            words.remove(0);
            Ok(Split {
                corpus,
                words,
                joined: None,
            })
        }
        // clap takes at most two for these commands; this guards any other
        // caller.
        (Words::One, n) => anyhow::bail!("expected a corpus and one query word, got {n} words"),
        (Words::Join, _) => {
            let first = name(&words[0]).map(str::to_owned);
            if let Some(corpus) = first.clone().filter(|n| known(n)) {
                words.remove(0);
                return Ok(Split {
                    corpus,
                    words,
                    joined: None,
                });
            }
            let corpus = for_dir(first.as_deref())?;
            Ok(Split {
                corpus,
                words,
                joined: first.filter(|n| is_corpus_name(n)),
            })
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
    let split = split(words, kind, &name, known, |tried| {
        let cwd = std::env::current_dir()
            .map_err(|e| anyhow::anyhow!("reading the current directory: {e}"))?;
        let (found, skipped) = codecite_core::corpora_for_skipping(data_dir, &cwd, None)?;
        let names: Vec<String> = found.corpora.into_iter().map(|c| c.corpus).collect();
        let unreadable: Vec<String> = skipped
            .iter()
            .map(|s| format!("{} ({})", s.corpus, s.error))
            .collect();
        if names.len() == 1 && !unreadable.is_empty() {
            eprintln!(
                "note: could not read {}, so it was not asked whether it indexes this directory",
                escape_controls(&unreadable.join(", "))
            );
        }
        // Every corpus's name, for the error when a tried word is none.
        let all = match tried {
            Some(_) if names.is_empty() => codecite_core::corpora(data_dir, None)?
                .corpora
                .into_iter()
                .map(|c| c.corpus)
                .collect(),
            _ => Vec::new(),
        };
        for_dir_answer(&DirLookup {
            names,
            unreadable,
            all,
            dir: &cwd,
            command,
            tried,
        })
    })?;
    if let Some(word) = &split.joined {
        eprintln!(
            "note: there is no corpus `{word}`, so it is part of the query, in `{}`, the corpus indexing this directory",
            split.corpus
        );
    }
    Ok((split.corpus, split.words))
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

/// What the lookup for the corpus indexing a directory found.
struct DirLookup<'a> {
    /// Every corpus that indexes `dir`.
    names: Vec<String>,
    /// Each corpus that couldn't be read, so might also index `dir`, with
    /// why.
    unreadable: Vec<String>,
    /// Every corpus there is; read only when a tried word was no corpus and
    /// none indexes `dir`.
    all: Vec<String>,
    /// The directory.
    dir: &'a Path,
    /// The command, for the example in the error.
    command: &'a str,
    /// A first word that was tried as a corpus and is none.
    tried: Option<&'a str>,
}

/// The corpus indexing the directory, or the error saying why there isn't
/// exactly one.
fn for_dir_answer(lookup: &DirLookup<'_>) -> anyhow::Result<String> {
    let dir = escape_controls(&lookup.dir.display().to_string());
    let names = &lookup.names;
    let unreadable = if lookup.unreadable.is_empty() {
        String::new()
    } else {
        format!(
            "; could not read {}",
            escape_controls(&lookup.unreadable.join(", "))
        )
    };
    match names.len() {
        0 => {
            let not_a_corpus = match lookup.tried {
                Some(word) => {
                    let known = if lookup.all.is_empty() {
                        "there are no corpora yet".to_owned()
                    } else {
                        format!("known corpora: {}", lookup.all.join(", "))
                    };
                    format!(
                        "`{}` is not a corpus ({known}), and ",
                        escape_controls(word)
                    )
                }
                None => String::new(),
            };
            anyhow::bail!(
                "{not_a_corpus}no corpus indexes {dir}{unreadable}: run `codecite index` here to \
                 index this repository, or name a corpus (`codecite corpora` lists them)"
            )
        }
        1 => Ok(names[0].clone()),
        _ => anyhow::bail!(
            "several corpora index {dir}: {}; name one, as in `codecite {} {} ...`",
            names.join(", "),
            lookup.command,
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

    fn here(_: Option<&str>) -> anyhow::Result<String> {
        Ok("here".into())
    }

    fn never(_: Option<&str>) -> anyhow::Result<String> {
        panic!("the directory lookup ran although a corpus was given")
    }

    fn split_of(
        words: &[&str],
        kind: Words,
        for_dir: impl FnOnce(Option<&str>) -> anyhow::Result<String>,
    ) -> anyhow::Result<Split<String>> {
        split(s(words), kind, name, known, for_dir)
    }

    fn split_as(corpus: &str, words: &[&str], joined: Option<&str>) -> Split<String> {
        Split {
            corpus: corpus.into(),
            words: s(words),
            joined: joined.map(str::to_owned),
        }
    }

    #[test]
    fn one_word_takes_the_directory_corpus() {
        for kind in [Words::Join, Words::One] {
            let split = split_of(&["retry backoff"], kind, here).unwrap();
            assert_eq!(split, split_as("here", &["retry backoff"], None));
        }
    }

    #[test]
    fn a_known_first_word_is_the_corpus() {
        let split = split_of(&["app", "retry backoff"], Words::Join, never).unwrap();
        assert_eq!(split, split_as("app", &["retry backoff"], None));
    }

    #[test]
    fn an_unknown_first_word_joins_the_query_and_is_reported() {
        // `retry` could name a corpus, so the caller notes that it doesn't:
        // a script's misspelt or unindexed corpus is never joined silently.
        let split = split_of(&["retry", "backoff"], Words::Join, here).unwrap();
        assert_eq!(
            split,
            split_as("here", &["retry", "backoff"], Some("retry"))
        );
    }

    #[test]
    fn only_a_first_word_that_could_name_a_corpus_is_reported() {
        let split = split_of(&["fn", "validate_token"], Words::Join, here).unwrap();
        assert_eq!(split.joined.as_deref(), Some("fn"));
        let split = split_of(&["jti=\\w+", "x"], Words::Join, here).unwrap();
        assert_eq!(split, split_as("here", &["jti=\\w+", "x"], None));
    }

    #[test]
    fn a_known_corpus_then_several_words() {
        let split = split_of(&["app", "retry", "backoff"], Words::Join, never).unwrap();
        assert_eq!(split, split_as("app", &["retry", "backoff"], None));
    }

    #[test]
    fn two_words_keep_their_meaning_without_a_lookup() {
        let unknown = |_: &str| -> bool { panic!("asked whether the corpus is known") };
        let split = split(
            s(&["nosuch", "Client.connect"]),
            Words::One,
            name,
            unknown,
            never,
        )
        .unwrap();
        assert_eq!(split, split_as("nosuch", &["Client.connect"], None));
    }

    #[test]
    fn the_directory_lookup_hears_the_tried_word() {
        let err = split_of(&["nosuch", "foo"], Words::Join, |tried| {
            anyhow::bail!("tried {tried:?}")
        })
        .unwrap_err();
        assert_eq!(err.to_string(), "tried Some(\"nosuch\")");
        let err = split_of(&["foo"], Words::One, |tried| {
            anyhow::bail!("tried {tried:?}")
        })
        .unwrap_err();
        assert_eq!(err.to_string(), "tried None");
    }

    #[test]
    fn three_words_are_too_many_for_one_word_commands() {
        let err = split_of(&["a", "b", "c"], Words::One, never).unwrap_err();
        assert!(err.to_string().contains("got 3 words"), "{err}");
    }

    fn lookup<'a>(names: &[&str], tried: Option<&'a str>) -> DirLookup<'a> {
        DirLookup {
            names: s(names),
            unreadable: Vec::new(),
            all: Vec::new(),
            dir: Path::new("/w"),
            command: "search",
            tried,
        }
    }

    #[test]
    fn no_match_says_how_to_index() {
        let err = for_dir_answer(&lookup(&[], None)).unwrap_err();
        assert_eq!(
            err.to_string(),
            "no corpus indexes /w: run `codecite index` here to index this repository, \
             or name a corpus (`codecite corpora` lists them)"
        );
    }

    #[test]
    fn no_match_after_a_tried_word_says_both() {
        let mut tried = lookup(&[], Some("retry"));
        tried.all = s(&["app", "specs"]);
        let err = for_dir_answer(&tried).unwrap_err();
        assert_eq!(
            err.to_string(),
            "`retry` is not a corpus (known corpora: app, specs), and no corpus indexes /w: \
             run `codecite index` here to index this repository, or name a corpus \
             (`codecite corpora` lists them)"
        );
        let err = for_dir_answer(&lookup(&[], Some("retry"))).unwrap_err();
        assert!(
            err.to_string()
                .starts_with("`retry` is not a corpus (there are no corpora yet), and"),
            "{err}"
        );
    }

    #[test]
    fn no_match_names_the_corpora_it_could_not_read() {
        let mut broken = lookup(&[], None);
        broken.unreadable = s(&["app (file is not a database)"]);
        let err = for_dir_answer(&broken).unwrap_err();
        assert!(
            err.to_string().starts_with(
                "no corpus indexes /w; could not read app (file is not a database): run"
            ),
            "{err}"
        );
    }

    #[test]
    fn several_matches_are_listed() {
        let mut several = lookup(&["a", "b"], None);
        several.command = "def";
        let err = for_dir_answer(&several).unwrap_err();
        assert_eq!(
            err.to_string(),
            "several corpora index /w: a, b; name one, as in `codecite def a ...`"
        );
    }

    #[test]
    fn one_match_is_the_corpus() {
        for tried in [None, Some("x")] {
            let corpus = for_dir_answer(&lookup(&["a"], tried)).unwrap();
            assert_eq!(corpus, "a");
        }
    }
}
