//! What a search finds in a row of the panel: the letters of each word in order, whatever comes between them,
//! as fzf does.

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
}

/// For the best to come first: the rank of the word that matches worst, then for all of them together how badly
/// they do, how many letters come between theirs, and how many words need more than the session's name.
pub type Order = (Rank, [usize; 3]);

/// Where a search was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub order: Order,
    /// The places of its letters, in characters and in order.
    pub hits: Vec<usize>,
}

/// Looks for each word of `query` in `text`, whose first characters, `session` of them, are the session's
/// name. None if any of them isn't there.
pub fn find(query: &str, text: &str, session: usize) -> Option<Match> {
    let text: Vec<_> = text.chars().map(small).collect();
    let mut found = Match { order: (Rank::Start, [0; 3]), hits: vec![] };
    for word in query.split_whitespace() {
        let places = closest(&word.chars().map(small).collect::<Vec<_>>(), &text)?;
        let (first, last) = (*places.first()?, *places.last()?);
        let between = last + 1 - first - places.len();
        let rank = match first {
            _ if between > 0 => Rank::Scattered,
            0 => Rank::Start,
            _ if first < session => Rank::Session,
            _ => Rank::Together,
        };
        let (worst, [all, letters, outside]) = found.order;
        let outside = outside + usize::from(last >= session);
        found.order = (worst.max(rank), [all + rank as usize, letters + between, outside]);
        found.hits.extend(places);
    }
    found.hits.sort_unstable();
    found.hits.dedup();
    Some(found)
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
            ("garden 2", "garden:2 term", Some(Rank::Together)),
            ("term garden", "garden:2 term", Some(Rank::Together)),
            ("term garden", "garden:1 code", None),
            ("", "garden:1 code", Some(Rank::Start)),
        ] {
            assert_eq!(rank(query, text), wanted, "{query:?} in {text:?}");
        }
    }

    #[test]
    fn of_two_with_scattered_letters_the_closest_are_better_and_then_the_session() {
        let order = |text: &str| find("tooldoor", text, text.find(':').unwrap()).unwrap().order;
        assert!(order("tool-door:1 code") < order("tool-shed-door:1 code"));
        assert!(order("tool-door:1 code") < order("barn:1 tool-door"), "each has one between them");
        assert!(order("barn:1 tool-door") < order("tool-shed-door:1 code"));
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
