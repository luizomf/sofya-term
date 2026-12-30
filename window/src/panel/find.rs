//! What a search finds in a row of the panel: the letters of each word in order, whatever comes between them,
//! as fzf does.

use std::ops::Range;

/// How well a row matches, the best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    /// The session's name starts with it.
    Start,
    /// It's in the session's name.
    Session,
    /// It's anywhere else.
    Together,
    /// Its letters are there, with others between them.
    Scattered,
    /// Some of it is nowhere but in the folder of the window.
    Folder,
}

/// For the best to come first: the rank of the word that matches worst, then for all of them together how badly
/// they do, and how many letters come between theirs.
pub type Order = (Rank, [usize; 2]);

/// Where a search was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub order: Order,
    /// The places of its letters, in characters and in order.
    pub hits: Vec<usize>,
}

/// Looks for each word of `query` in `text`, whose first characters, `session` of them, are the session's
/// name. None if any of them isn't there. Beside another word a number is that of the window, if it has that one: `notes 1`
/// isn't about the `1` in the name of a machine.
pub fn find(query: &str, text: &str, session: usize) -> Option<Match> {
    let text: Vec<_> = text.chars().map(small).collect();
    let mut found = Match { order: (Rank::Start, [0; 2]), hits: vec![] };
    let number = number(&text, session).filter(|_| query.split_whitespace().nth(1).is_some());
    for word in query.split_whitespace() {
        let word: Vec<_> = word.chars().map(small).collect();
        let is_number = number.as_ref().is_some_and(|number| text[number.clone()] == word);
        let places =
            number.clone().filter(|_| is_number).map_or_else(|| closest(&word, &text), |n| Some(n.collect()))?;
        let (first, last) = (*places.first()?, *places.last()?);
        let between = last + 1 - first - places.len();
        let rank = match first {
            _ if is_number => Rank::Start,
            _ if between > 0 => Rank::Scattered,
            0 => Rank::Start,
            _ if first < session => Rank::Session,
            _ => Rank::Together,
        };
        let (worst, [all, letters]) = found.order;
        found.order = (worst.max(rank), [all + rank as usize, letters + between]);
        found.hits.extend(places);
    }
    found.hits.sort_unstable();
    found.hits.dedup();
    Some(found)
}

/// Where the number of a window is, after its session's name and a colon.
fn number(text: &[char], session: usize) -> Option<Range<usize>> {
    let rest = text.get(session + 1..)?;
    let long = rest.iter().position(|one| !one.is_ascii_digit()).unwrap_or(rest.len());
    (long > 0).then(|| session + 1..session + 1 + long)
}

/// The same as `find`, where that found nothing, with the folder of a window to look in too: a word that isn't in `text` has
/// to be in `folder` with nothing between its letters, or it would be in nearly any. The places in the folder come
/// after the match, and of two that would do it's the one nearer to its end.
pub fn find_with_folder(query: &str, text: &str, session: usize, folder: &str) -> Option<(Match, Vec<usize>)> {
    let folder: Vec<_> = folder.chars().map(small).collect();
    let mut found = Match { order: (Rank::Folder, [0; 2]), hits: vec![] };
    let mut in_folder = vec![];
    for word in query.split_whitespace() {
        if let Some(there) = find(word, text, session) {
            found.hits.extend(there.hits);
        } else {
            let word: Vec<_> = word.chars().map(small).collect();
            let at = folder.windows(word.len()).rposition(|part| part == word)?;
            in_folder.extend(at..at + word.len());
        }
    }
    for hits in [&mut found.hits, &mut in_folder] {
        hits.sort_unstable();
        hits.dedup();
    }
    Some((found, in_folder))
}

/// Whether each word of this name was typed whole. `docs garden` has all of `garden-docs`, and only a part of `garden-docs2`.
pub fn has_all_of(query: &str, name: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        let words = text.split(|one: char| !one.is_alphanumeric()).filter(|word| !word.is_empty());
        words.map(|word| word.chars().map(small).collect()).collect()
    };
    let (typed, named) = (words(query), words(name));
    !named.is_empty() && named.iter().all(|word| typed.contains(word))
}

/// One character for each, so that places stay what they are.
fn small(character: char) -> char {
    character.to_lowercase().next().unwrap_or(character)
}

/// Where the letters are in order and as close together as they can be: the first such place.
fn closest(word: &[char], text: &[char]) -> Option<Vec<usize>> {
    let (last, others) = word.split_last()?;
    let back_from = |end: usize| {
        let mut places = vec![end];
        let mut end = end;
        for letter in others.iter().rev() {
            end = text[..end].iter().rposition(|one| one == letter)?;
            places.push(end);
        }
        places.reverse();
        Some(places)
    };
    let ends = text.iter().enumerate().filter(|(_, letter)| *letter == last);
    ends.filter_map(|(end, _)| back_from(end)).min_by_key(|places| places[places.len() - 1] - places[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rank(query: &str, text: &str) -> Option<Rank> {
        find(query, text, text.find(':').unwrap()).map(|found| found.order.0)
    }

    #[test]
    fn letters_are_found_in_order_and_ranked_by_where_they_are() {
        for (query, text, wanted) in [
            ("gar", "garden:1 code", Some(Rank::Start)),
            ("GAR", "Garden:1 code", Some(Rank::Start)),
            ("den", "garden:1 code", Some(Rank::Session)),
            ("code", "garden:1 code", Some(Rank::Together)),
            ("garden:1", "garden:1 code", Some(Rank::Start)),
            ("garden2", "garden:2 term", Some(Rank::Scattered)),
            ("gterm", "garden:2 term", Some(Rank::Scattered)),
            ("mret", "garden:2 term", None),
            ("garden 2", "garden:2 term", Some(Rank::Start)),
            ("garden 2", "garden:12 term", Some(Rank::Together)),
            ("garden 2", "garden-2:1 term", Some(Rank::Session)),
            ("2", "garden:2 term", Some(Rank::Together)),
            ("term garden", "garden:2 term", Some(Rank::Together)),
            ("term garden", "garden:1 code", None),
            ("", "garden:1 code", Some(Rank::Start)),
        ] {
            assert_eq!(rank(query, text), wanted, "{query:?} in {text:?}");
        }
    }

    #[test]
    fn a_word_that_no_name_has_may_be_in_the_folder_in_one_piece() {
        let found = |query| {
            let (found, folder) = find_with_folder(query, "garden:1 code", 6, "data-docs-docs")?;
            Some((found.order.0, found.hits, folder))
        };
        assert_eq!(found("docs"), Some((Rank::Folder, vec![], vec![10, 11, 12, 13])), "the one at the end");
        assert_eq!(found("gar data"), Some((Rank::Folder, vec![0, 1, 2], vec![0, 1, 2, 3])));
        assert_eq!(found("dta"), None, "scattered letters say nothing");
        assert_eq!(found("docs nowhere"), None);
    }

    #[test]
    fn the_letters_that_light_up_are_as_close_together_as_they_can_be() {
        let hits = |query, text: &str| find(query, text, text.find(':').unwrap()).unwrap().hits;
        assert_eq!(hits("term", "tree:1 term"), [7, 8, 9, 10], "and not the first t");
        assert_eq!(hits("ab", "aab:1 ab"), [1, 2], "the first of two that are as close");
        assert_eq!(hits("é2", "CAFÉ:2 x"), [3, 5], "by characters, not bytes");
        assert_eq!(hits("co de", "a:1 code"), [4, 5, 6, 7]);
        // The capital of this one is longer than itself.
        assert_eq!(hits("x", "İİ:1 x"), [5]);
    }
}
