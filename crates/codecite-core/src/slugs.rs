//! GitHub-style heading anchors: the slug a heading's `#anchor` is cited by.

use std::collections::HashSet;

/// GitHub-style heading anchors, with `-1`, `-2`, … on a repeated one.
#[derive(Default)]
pub struct Slugs {
    seen: HashSet<String>,
}

impl Slugs {
    /// The anchor for a heading with `title`: lowercase, letters, digits,
    /// `-` and `_` kept, spaces as `-`, anything else dropped.
    pub fn slug(&mut self, title: &str) -> String {
        let base: String = title
            .chars()
            .filter_map(|c| match c {
                ' ' => Some('-'),
                c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
                _ => None,
            })
            .flat_map(char::to_lowercase)
            .collect();
        let mut slug = base.clone();
        let mut n = 0;
        while !self.seen.insert(slug.clone()) {
            n += 1;
            slug = format!("{base}-{n}");
        }
        slug
    }
}

#[cfg(test)]
mod tests {
    use super::Slugs;

    #[test]
    fn slug_lowercases_and_keeps_letters_digits_dash_and_underscore() {
        let mut slugs = Slugs::default();
        assert_eq!(slugs.slug("Hello, World_2-x!"), "hello-world_2-x");
    }

    #[test]
    fn a_repeated_heading_gets_a_counter() {
        let mut slugs = Slugs::default();
        assert_eq!(slugs.slug("Usage"), "usage");
        assert_eq!(slugs.slug("Usage"), "usage-1");
        assert_eq!(slugs.slug("Usage"), "usage-2");
    }
}
