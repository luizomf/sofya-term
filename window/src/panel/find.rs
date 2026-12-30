//! What a search finds in a row of the panel: the letters of each word in order, whatever comes between them,
//! as fzf does. But a row has many names in it, and all the letters of a word are in one of them, or `dot` would be in
//! any `hugo:1 term`.
//!
//! fzf gives points to each letter. Here a match is only of one kind or another, for many to do equally well: among those,
//! the ones that are awake and were used last come first.

use std::ops::Range;

/// How well a row matches, the best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    /// The session's name starts with it.
    Start,
    /// A word starts with it, in any name.
    Word,
    /// It's in the session's name.
    Session,
    /// It's anywhere else.
    Together,
    /// Its letters are there, with others between them, and the first one starts a word.
    Spread,
    /// The same, from the middle of a word.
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

/// Looks for each word of `query` in `text`, which has a name in each line. The first characters, `session` of them, are the
/// session's name, with its machine in another line if it's far, and the window's number comes after a colon. None if any
/// of them isn't there. Beside another word a number is that of the window, if it has that one: `notes 1` isn't about the
/// `1` in the name of a machine.
pub fn find(query: &str, text: &str, session: usize) -> Option<Match> {
    let text: Vec<_> = text.chars().map(small).collect();
    let mut found = Match { order: (Rank::Start, [0; 2]), hits: vec![] };
    let number = number(&text, session);
    let has_others = query.split_whitespace().nth(1).is_some();
    for word in query.split_whitespace() {
        let word: Vec<_> = word.chars().map(small).collect();
        let is_number = has_others && !number.is_empty() && text[number.clone()] == word;
        let (rank, between, places) = if is_number {
            (Rank::Start, 0, number.clone().collect())
        } else {
            let whole = closest(&word, &text, 0..text.len());
            whole.into_iter().chain(with_number(&word, &text, session, &number)).min()?
        };
        let (worst, [all, letters]) = found.order;
        found.order = (worst.max(rank), [all + rank as usize, letters + between]);
        found.hits.extend(places);
    }
    found.hits.sort_unstable();
    found.hits.dedup();
    Some(found)
}

/// Where the number of a window is, after its session's name and a colon. Empty if it has none.
fn number(text: &[char], session: usize) -> Range<usize> {
    let rest = text.get(session + 1..).unwrap_or_default();
    let long = rest.iter().position(|one| !one.is_ascii_digit()).unwrap_or(rest.len());
    session + 1..session + 1 + long
}

/// A word that is about the number too, as `gar2` and `garden:2`: the letters are in the name of the session or of its
/// machine, and the number begins with the digits.
fn with_number(word: &[char], text: &[char], session: usize, number: &Range<usize>) -> Option<Found> {
    let digits = word.iter().rev().take_while(|one| one.is_ascii_digit()).count();
    let (letters, digits) = word.split_at(word.len() - digits);
    let name = letters.strip_suffix(&[':']).unwrap_or(letters);
    if name.len() == word.len() || !text.get(number.clone())?.starts_with(digits) {
        return None;
    }
    let (rank, between, mut places) = closest(name, text, 0..session)?;
    places.extend((number.start..).take(digits.len()));
    Some((rank.max(Rank::Word), between, places))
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

/// How well a word matches, how many letters come between its own, and where these are: the best comes first.
type Found = (Rank, usize, Vec<usize>);

/// The best place for the word in one of the names of this part of the text: the first of those that do as well.
fn closest(word: &[char], text: &[char], part: Range<usize>) -> Option<Found> {
    let (last, others) = word.split_last()?;
    let back_from = |end: usize| {
        let name = text[..end].iter().rposition(|one| *one == '\n').map_or(0, |line| line + 1);
        let mut places = vec![end];
        let mut first = end;
        for letter in others.iter().rev() {
            first = name + text[name..first].iter().rposition(|one| one == letter)?;
            places.push(first);
        }
        places.reverse();
        let between = end + 1 - first - places.len();
        let starts = first == name || !text[first - 1].is_alphanumeric();
        let rank = match (between, starts) {
            (0, true) if first == 0 => Rank::Start,
            (0, true) => Rank::Word,
            (0, false) if name == 0 => Rank::Session,
            (0, false) => Rank::Together,
            (_, true) => Rank::Spread,
            (_, false) => Rank::Scattered,
        };
        Some((rank, between, places))
    };
    part.filter(|end| text[*end] == *last).filter_map(back_from).min()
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
            ("gar", "garden:1\ncode", Some(Rank::Start)),
            ("GAR", "Garden:1\ncode", Some(Rank::Start)),
            ("den", "garden:1\ncode", Some(Rank::Session)),
            ("code", "garden:1\ncode", Some(Rank::Word)),
            ("ode", "garden:1\ncode", Some(Rank::Together)),
            ("shed", "garden-shed:1\ncode", Some(Rank::Word)),
            ("garden:1", "garden:1\ncode", Some(Rank::Start)),
            ("garden:", "garden:1\ncode", Some(Rank::Start)),
            ("gdn", "garden:1\ncode", Some(Rank::Spread)),
            ("rdn", "garden:1\ncode", Some(Rank::Scattered)),
            ("garden2", "garden:2\nterm", Some(Rank::Word)),
            ("gar1", "garden:12\nterm", Some(Rank::Word)),
            ("gar2", "garden:12\nterm", Some(Rank::Spread)),
            ("gterm", "garden:2\nterm", None),
            ("mret", "garden:2\nterm", None),
            ("garden 2", "garden:2\nterm", Some(Rank::Start)),
            ("garden 2", "garden:12\nterm", Some(Rank::Session)),
            ("garden 2", "garden-2:1\nterm", Some(Rank::Word)),
            ("2", "garden:2\nterm", Some(Rank::Word)),
            ("term garden", "garden:2\nterm", Some(Rank::Word)),
            ("term garden", "garden:1\ncode", None),
            ("", "garden:1\ncode", Some(Rank::Start)),
        ] {
            assert_eq!(rank(query, text), wanted, "{query:?} in {text:?}");
        }
    }

    #[test]
    fn a_word_that_no_name_has_may_be_in_the_folder_in_one_piece() {
        let found = |query| {
            let (found, folder) = find_with_folder(query, "garden:1\ncode", 6, "data-docs-docs")?;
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
        assert_eq!(hits("term", "tree:1\nterm"), [7, 8, 9, 10], "and not the first t");
        assert_eq!(hits("ab", "aab:1\ncab"), [1, 2], "the first of two that are as close");
        assert_eq!(hits("ab", "aab:1\nab"), [6, 7], "but the start of a word before it");
        assert_eq!(hits("é2", "CAFÉ:2\nx"), [3, 5], "by characters, not bytes");
        assert_eq!(hits("co de", "a:1\ncode"), [4, 5, 6, 7]);
        // The capital of this one is longer than itself.
        assert_eq!(hits("x", "İİ:1\nx"), [5]);
    }
}
