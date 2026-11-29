//! Turns a query command's positionals into a corpus and a query, taking the
//! corpus from the current directory when the command names none (#337).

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
}
